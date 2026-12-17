//! In-flight body byte budget integration tests.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use common::*;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

#[tokio::test]
async fn inflight_body_budget_rejects_known_and_chunked_and_releases() {
    let dir = temp_dir("inflight");
    let mut cfg = base_config(&dir);
    cfg.workers = 1;
    cfg.queue = 4;
    cfg.max_body = 1024;
    cfg.max_inflight_bytes = 64;
    cfg.eval_timeout = Duration::from_secs(4);
    cfg.shutdown_grace = Duration::from_millis(500);
    let (_engine, state) = engine();
    let srv = TestServer::start(cfg, state.clone()).await;
    let addr = srv.addr;
    assert_eq!(put(addr, "block", "block").await.status, 200);
    assert_eq!(put(addr, "echo", "echo").await.status, 200);

    // Occupy 40 of the 64 available bytes with a running evaluation.
    let first_body = vec![b'a'; 40];
    let first = tokio::spawn(async move {
        send_request(addr, "POST", "/v1/rules/block/evaluate", &first_body, &[]).await
    });
    assert!(wait_until(|| state.gate.waiting() == 1, Duration::from_secs(2)).await);
    let mut gauge = false;
    let deadline = Instant::now() + Duration::from_secs(1);
    while Instant::now() < deadline {
        if call(addr, "GET", "/metrics", b"")
            .await
            .text()
            .contains("jsonatad_inflight_body_bytes 40")
        {
            gauge = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert!(gauge, "running job bytes not counted");

    // Known Content-Length that does not fit: 503 with Retry-After before the
    // client sends any body.
    let head = "POST /v1/rules/block/evaluate HTTP/1.1\r\nHost: x\r\nContent-Length: 32\r\n\r\n";
    let started = Instant::now();
    let out = tokio::time::timeout(
        Duration::from_secs(1),
        raw_exchange(addr, head.as_bytes(), Duration::from_millis(800)),
    )
    .await
    .expect("503 should not wait for the body");
    assert!(started.elapsed() < Duration::from_millis(800));
    let r = parse_response(&out);
    assert_eq!(r.status, 503);
    assert_eq!(r.header("retry-after"), Some("1"));
    assert_eq!(r.json()["error"]["code"], "inflight_limit_exceeded");
    assert_eq!(r.header("connection"), Some("close"));

    // Chunked body that crosses the remaining limit.
    let mut chunked = Vec::new();
    chunked.extend_from_slice(
        b"POST /v1/rules/block/evaluate HTTP/1.1\r\nHost: x\r\nTransfer-Encoding: chunked\r\n\r\n",
    );
    for _ in 0..2 {
        chunked.extend_from_slice(b"10\r\n");
        chunked.extend_from_slice(&[b'b'; 16]);
        chunked.extend_from_slice(b"\r\n");
    }
    chunked.extend_from_slice(b"0\r\n\r\n");
    let out = tokio::time::timeout(
        Duration::from_secs(1),
        raw_exchange(addr, &chunked, Duration::from_millis(800)),
    )
    .await
    .expect("chunked crossing should be quick");
    let r = parse_response(&out);
    assert_eq!(r.status, 503);
    assert_eq!(r.header("retry-after"), Some("1"));
    assert_eq!(r.json()["error"]["code"], "inflight_limit_exceeded");
    assert_eq!(r.header("connection"), Some("close"));

    // Parse failure and queue-full style exits release their reservations.
    let r = send_request(addr, "POST", "/v1/evaluate", b"{", &[]).await;
    assert_eq!(r.status, 400);
    let mut still_40 = false;
    let deadline = Instant::now() + Duration::from_secs(1);
    while Instant::now() < deadline {
        if call(addr, "GET", "/metrics", b"")
            .await
            .text()
            .contains("jsonatad_inflight_body_bytes 40")
        {
            still_40 = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert!(still_40, "failed request did not release its body bytes");

    // After the running job finishes the budget returns to zero and a chunked
    // accepted body works normally.
    state.gate.release();
    let r = first.await.unwrap();
    assert_eq!(r.status, 200);
    let mut zero = false;
    let deadline = Instant::now() + Duration::from_secs(1);
    while Instant::now() < deadline {
        if call(addr, "GET", "/metrics", b"")
            .await
            .text()
            .contains("jsonatad_inflight_body_bytes 0")
        {
            zero = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert!(zero, "budget not released after evaluation");
    assert_eq!(state.evaluate_count.load(Ordering::SeqCst), 1);

    let body = b"{\"a\":1}";
    let mut ok_chunked = Vec::new();
    ok_chunked.extend_from_slice(
        b"POST /v1/rules/echo/evaluate HTTP/1.1\r\nHost: x\r\nTransfer-Encoding: chunked\r\n\r\n",
    );
    ok_chunked.extend_from_slice(format!("{:x}\r\n", body.len()).as_bytes());
    ok_chunked.extend_from_slice(body);
    ok_chunked.extend_from_slice(b"\r\n0\r\n\r\n");
    let out = raw_exchange(addr, &ok_chunked, Duration::from_millis(800)).await;
    let r = parse_response(&out);
    assert_eq!(r.status, 200);
    assert_eq!(r.text(), r#"{"result":{"a":1}}"#);
    let metrics = call(addr, "GET", "/metrics", b"").await.text();
    assert!(metrics.contains("jsonatad_inflight_body_bytes 0"));
    assert!(metrics.contains("jsonatad_log_lines_dropped_total 0"));

    srv.shutdown().await;
}

#[tokio::test]
async fn lingering_connections_do_not_delay_shutdown() {
    let dir = temp_dir("lingershut");
    let mut cfg = base_config(&dir);
    cfg.shutdown_grace = Duration::from_secs(2);
    let (_engine, state) = engine();
    let mut srv = TestServer::start(cfg, state).await;
    let addr = srv.addr;

    // Send an early-413-triggering declared body and never finish the body.
    let mut stream = tokio::net::TcpStream::connect(addr).await.unwrap();
    use tokio::io::AsyncWriteExt;
    stream
        .write_all(b"POST /v1/evaluate HTTP/1.1\r\nHost: x\r\nContent-Length: 99999999\r\n\r\n")
        .await
        .unwrap();
    // Read just the 413 response head to ensure the response was written.
    let mut buf = [0u8; 256];
    use tokio::io::AsyncReadExt;
    let n = stream.read(&mut buf).await.unwrap();
    assert!(n > 0);
    assert!(String::from_utf8_lossy(&buf[..n]).contains("413"));
    let started = Instant::now();
    let server = srv.server.take().unwrap();
    server.shutdown().await;
    assert!(
        started.elapsed() < Duration::from_millis(800),
        "lingering connection delayed shutdown: {:?}",
        started.elapsed()
    );
    drop(stream);
    let _ = std::fs::remove_dir_all(&srv.dir);
}
