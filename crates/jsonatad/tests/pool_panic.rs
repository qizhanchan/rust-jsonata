//! Worker pool, disconnect, panic, and shutdown integration tests.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::*;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

async fn metrics(addr: std::net::SocketAddr) -> String {
    call(addr, "GET", "/metrics", b"").await.text()
}

#[tokio::test]
async fn bounded_queue_503_retry_after_and_health_unblocked() {
    let dir = temp_dir("queue");
    let mut cfg = base_config(&dir);
    cfg.workers = 1;
    cfg.queue = 1;
    cfg.eval_timeout = Duration::from_secs(4);
    cfg.shutdown_grace = Duration::from_millis(500);
    let (_engine, state) = engine();
    let srv = TestServer::start(cfg, state.clone()).await;
    let addr = srv.addr;
    assert_eq!(put(addr, "block", "block").await.status, 200);
    assert_eq!(put(addr, "session", "session").await.status, 200);

    let first = tokio::spawn(async move { run_rule(addr, "block", b"{}").await });
    assert!(wait_until(|| state.gate.waiting() == 1, Duration::from_secs(1)).await);

    let second = tokio::spawn(async move { run_rule(addr, "block", b"{}").await });
    // Poll metrics asynchronously until one job is queued.
    let mut queued = false;
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline {
        if metrics(addr).await.contains("jsonatad_queue_length 1") {
            queued = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(queued, "second evaluation did not queue");

    // Third is rejected immediately with 503 and Retry-After.
    let r = tokio::time::timeout(Duration::from_secs(1), run_rule(addr, "block", b"{}"))
        .await
        .expect("503 should be immediate");
    assert_eq!(r.status, 503);
    assert_eq!(r.json()["error"]["code"], "queue_full");
    assert_eq!(r.header("retry-after"), Some("1"));

    // /healthz and /metrics never wait for the queue.
    let started = Instant::now();
    let r = tokio::time::timeout(
        Duration::from_millis(500),
        call(addr, "GET", "/healthz", b""),
    )
    .await
    .expect("healthz blocked by worker");
    assert_eq!(r.status, 200);
    assert!(started.elapsed() < Duration::from_millis(500));
    assert!(metrics(addr).await.contains("jsonatad_queue_length 1"));

    state.gate.release();
    let r1 = first.await.unwrap();
    let r2 = second.await.unwrap();
    assert_eq!(r1.status, 200);
    assert_eq!(r2.status, 200);
    assert!(wait_until(|| state.gate.waiting() == 0, Duration::from_secs(1)).await);
    srv.shutdown().await;
}

#[tokio::test]
async fn disconnected_queued_job_is_dropped_without_evaluation() {
    let dir = temp_dir("disconnect");
    let mut cfg = base_config(&dir);
    cfg.workers = 1;
    cfg.queue = 4;
    cfg.eval_timeout = Duration::from_secs(4);
    cfg.shutdown_grace = Duration::from_millis(500);
    let (_engine, state) = engine();
    let srv = TestServer::start(cfg, state.clone()).await;
    let addr = srv.addr;
    assert_eq!(put(addr, "block", "block").await.status, 200);

    for (label, body, reset) in [
        ("close-with-body", true, false),
        ("reset-with-body", true, true),
        ("close-without-body", false, false),
        ("reset-without-body", false, true),
    ] {
        state.gate.close();
        let first = tokio::spawn(async move { run_rule(addr, "block", b"{}").await });
        assert!(
            wait_until(|| state.gate.waiting() == 1, Duration::from_secs(1)).await,
            "{label}: first job did not start"
        );
        let before = state.evaluate_count.load(Ordering::SeqCst);

        let mut stream = TcpStream::connect(addr).await.unwrap();
        let request: &[u8] = if body {
            b"POST /v1/rules/block/evaluate HTTP/1.1\r\nHost: x\r\nContent-Length: 2\r\n\r\n{}"
        } else {
            b"POST /v1/rules/block/evaluate HTTP/1.1\r\nHost: x\r\n\r\n"
        };
        stream.write_all(request).await.unwrap();
        let mut queued = false;
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline {
            let m = metrics(addr).await;
            if m.contains("jsonatad_queue_length 1") {
                queued = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert!(queued, "{label}: second request did not queue");
        assert_eq!(
            state.evaluate_count.load(Ordering::SeqCst),
            before,
            "{label}: queued job ran too early"
        );
        if reset {
            stream.set_zero_linger().unwrap();
        }
        drop(stream);

        let mut freed = false;
        let mut last_metrics = String::new();
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline {
            let m = metrics(addr).await;
            last_metrics = m.clone();
            if m.contains("jsonatad_queue_length 0") && m.contains("jsonatad_inflight_body_bytes 2")
            {
                freed = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert!(
            freed,
            "{label}: queued job or its body bytes were not released on disconnect; {last_metrics}"
        );

        state.gate.release();
        let r = first.await.unwrap();
        assert_eq!(r.status, 200, "{label}");
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(
            state.evaluate_count.load(Ordering::SeqCst),
            before,
            "{label}: disconnected job was evaluated"
        );
        let mut zero = false;
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline {
            if metrics(addr)
                .await
                .contains("jsonatad_inflight_body_bytes 0")
            {
                zero = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert!(
            zero,
            "{label}: body budget not released after first request"
        );
        assert!(wait_until(|| state.gate.waiting() == 0, Duration::from_secs(1)).await);
    }
    srv.shutdown().await;
}

#[tokio::test]
async fn panics_are_caught_sessions_replaced_and_server_survives() {
    let dir = temp_dir("panic");
    let mut cfg = base_config(&dir);
    cfg.workers = 1;
    cfg.queue = 4;
    cfg.shutdown_grace = Duration::from_millis(500);
    let (_engine, state) = engine();
    let srv = TestServer::start(cfg, state.clone()).await;
    let addr = srv.addr;

    assert_eq!(put(addr, "session", "session").await.status, 200);
    assert_eq!(put(addr, "panic", "panic").await.status, 200);

    let r = run_rule(addr, "session", b"{}").await;
    assert_eq!(r.text(), r#"{"result":{"n":1}}"#);
    let r = run_rule(addr, "session", b"{}").await;
    assert_eq!(r.text(), r#"{"result":{"n":2}}"#);

    // Compile panic: 500 with no details, session replaced, rule not stored.
    let r = put(addr, "compile_panic", "compile_panic").await;
    assert_eq!(r.status, 500);
    assert_eq!(
        r.text(),
        r#"{"error":{"code":"internal_error","message":"internal error"}}"#
    );
    assert_eq!(
        call(addr, "GET", "/v1/rules/compile_panic", b"")
            .await
            .status,
        404
    );
    assert!(state.sessions_dropped.load(Ordering::SeqCst) >= 1);
    let r = run_rule(addr, "session", b"{}").await;
    assert_eq!(r.text(), r#"{"result":{"n":1}}"#);

    // Evaluation panic: 500 with no details, session replaced, worker survives.
    let r = run_rule(addr, "panic", b"{\"secret\":\"input-data\"}").await;
    assert_eq!(r.status, 500);
    assert_eq!(
        r.text(),
        r#"{"error":{"code":"internal_error","message":"internal error"}}"#
    );
    assert_eq!(call(addr, "GET", "/healthz", b"").await.status, 200);
    let r = run_rule(addr, "session", b"{}").await;
    assert_eq!(r.text(), r#"{"result":{"n":1}}"#);
    // A second panic still leaves the worker healthy.
    let r = run_rule(addr, "panic", b"{}").await;
    assert_eq!(r.status, 500);
    let r = run_rule(addr, "session", b"{}").await;
    assert_eq!(r.text(), r#"{"result":{"n":1}}"#);
    assert!(state.sessions_created.load(Ordering::SeqCst) >= 4);

    srv.shutdown().await;
}

#[tokio::test]
async fn graceful_shutdown_waits_for_inflight_request() {
    let dir = temp_dir("shutdown");
    let mut cfg = base_config(&dir);
    cfg.workers = 1;
    cfg.shutdown_grace = Duration::from_secs(2);
    let (_engine, state) = engine();
    let mut srv = TestServer::start(cfg, state.clone()).await;
    let addr = srv.addr;
    assert_eq!(put(addr, "slow", "sleep:200").await.status, 200);

    let request = tokio::spawn(async move { run_rule(addr, "slow", b"{}").await });
    assert!(
        wait_until(
            || state.evaluate_count.load(Ordering::SeqCst) >= 1,
            Duration::from_secs(1)
        )
        .await
    );
    tokio::time::sleep(Duration::from_millis(30)).await;
    let started = Instant::now();
    let server = srv.server.take().unwrap();
    server.shutdown().await;
    let elapsed = started.elapsed();
    let r = request.await.unwrap();
    assert_eq!(r.status, 200);
    assert_eq!(r.text(), r#"{"result":true}"#);
    assert!(elapsed >= Duration::from_millis(80), "elapsed {elapsed:?}");
    assert!(elapsed < Duration::from_secs(2), "elapsed {elapsed:?}");
    let _ = std::fs::remove_dir_all(&srv.dir);
}

#[tokio::test]
async fn idle_keepalive_connection_does_not_delay_shutdown() {
    let dir = temp_dir("idle");
    let mut cfg = base_config(&dir);
    cfg.shutdown_grace = Duration::from_secs(2);
    let (_engine, state) = engine();
    let mut srv = TestServer::start(cfg, state).await;
    let addr = srv.addr;

    let mut stream = TcpStream::connect(addr).await.unwrap();
    stream
        .write_all(b"GET /healthz HTTP/1.1\r\nHost: x\r\n\r\n")
        .await
        .unwrap();
    let head = read_response_head(&mut stream).await;
    assert!(head.starts_with("HTTP/1.1 200"));
    // Keep the connection open but idle.
    let started = Instant::now();
    let server = srv.server.take().unwrap();
    server.shutdown().await;
    let elapsed = started.elapsed();
    assert!(elapsed < Duration::from_millis(800), "elapsed {elapsed:?}");
    drop(stream);
    let _ = std::fs::remove_dir_all(&srv.dir);
}

#[tokio::test]
async fn shutdown_force_closes_after_grace_period() {
    let dir = temp_dir("hardshutdown");
    let mut cfg = base_config(&dir);
    cfg.workers = 1;
    cfg.queue = 4;
    cfg.eval_timeout = Duration::from_secs(4);
    cfg.shutdown_grace = Duration::from_millis(200);
    let (_engine, state) = engine();
    let mut srv = TestServer::start(cfg, state.clone()).await;
    let addr = srv.addr;
    assert_eq!(put(addr, "block", "block").await.status, 200);

    let client = tokio::spawn(async move {
        let mut s = TcpStream::connect(addr).await.unwrap();
        s.write_all(
            b"POST /v1/rules/block/evaluate HTTP/1.1\r\nHost: x\r\nContent-Length: 2\r\n\r\n{}",
        )
        .await
        .unwrap();
        let mut out = Vec::new();
        let _ = s.read_to_end(&mut out).await;
        out
    });
    assert!(wait_until(|| state.gate.waiting() == 1, Duration::from_secs(1)).await);
    let started = Instant::now();
    let server = srv.server.take().unwrap();
    server.shutdown().await;
    let elapsed = started.elapsed();
    assert!(elapsed >= Duration::from_millis(150), "elapsed {elapsed:?}");
    assert!(elapsed < Duration::from_millis(1200), "elapsed {elapsed:?}");
    state.gate.release();
    let _ = tokio::time::timeout(Duration::from_secs(1), client).await;
    let _ = std::fs::remove_dir_all(&srv.dir);
}

async fn read_response_head(stream: &mut TcpStream) -> String {
    let mut buf = Vec::new();
    loop {
        let mut tmp = [0u8; 1024];
        let n = stream.read(&mut tmp).await.unwrap();
        assert!(n > 0);
        buf.extend_from_slice(&tmp[..n]);
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&buf[..pos]).into_owned();
            // Drain the small healthz body if already present; enough for idle test.
            let _ = pos;
            return head;
        }
    }
}
