//! Persistence and crash-recovery HTTP integration tests.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::*;
use std::sync::atomic::Ordering;
use std::time::Duration;

#[tokio::test]
async fn rules_persist_across_restart_and_deleted_tombstones_hold() {
    let dir = temp_dir("restart");
    let (_engine, state) = engine();
    let mut srv = TestServer::start(base_config(&dir), state).await;
    let addr = srv.addr;
    assert_eq!(put(addr, "Order", "echo").await.json()["version"], 1);
    assert_eq!(put(addr, "order", "result:1").await.json()["version"], 1);
    assert_eq!(
        call(addr, "DELETE", "/v1/rules/order", b"").await.status,
        200
    );
    // Take the server down without deleting the data directory.
    let server = srv.server.take().unwrap();
    server.shutdown().await;
    drop(srv);

    let (_engine, state2) = engine();
    let srv2 = TestServer::start(base_config(&dir), state2).await;
    let addr2 = srv2.addr;
    assert_eq!(run_rule(addr2, "Order", b"{\"a\":1}").await.status, 200);
    assert_eq!(call(addr2, "GET", "/v1/rules/order", b"").await.status, 404);
    assert_eq!(run_rule(addr2, "order", b"{}").await.status, 404);
    let r = put(addr2, "order", "result:2").await;
    assert_eq!(
        r.json()["version"],
        2,
        "deleted version numbers must not be reused"
    );
    let r = put(addr2, "Order", "echo").await;
    assert_eq!(r.json()["version"], 1, "same text gives existing version");
    srv2.shutdown().await;
}

#[tokio::test]
async fn concurrent_puts_same_rule_serialised_and_pruning_lazy_compile() {
    let dir = temp_dir("concurrent");
    let (_engine, state) = engine();
    let mut cfg = base_config(&dir);
    cfg.keep_versions = 2;
    let srv = TestServer::start(cfg, state.clone()).await;
    let addr = srv.addr;

    let a = tokio::spawn(async move { put(addr, "conc", "result:1").await });
    let b = tokio::spawn(async move { put(addr, "conc", "result:2").await });
    let ra = a.await.unwrap();
    let rb = b.await.unwrap();
    assert_eq!(ra.status, 200);
    assert_eq!(rb.status, 200);
    let va = ra.json()["version"].as_u64().unwrap();
    let vb = rb.json()["version"].as_u64().unwrap();
    let mut versions = vec![va, vb];
    versions.sort();
    assert_eq!(versions, vec![1, 2]);
    let v2_result = if va == 2 { "1" } else { "2" };

    assert_eq!(put(addr, "conc", "result:3").await.json()["version"], 3);
    // keep_versions=2: version 1 is pruned, version 2 is kept but lazily compiled.
    assert_eq!(
        call(addr, "GET", "/v1/rules/conc?version=1", b"")
            .await
            .status,
        404
    );
    assert_eq!(
        send_request(
            addr,
            "POST",
            "/v1/rules/conc/evaluate?version=1",
            b"{}",
            &[]
        )
        .await
        .status,
        404
    );
    let before = state.compile_count.load(Ordering::SeqCst);
    let r = send_request(
        addr,
        "POST",
        "/v1/rules/conc/evaluate?version=2",
        b"{}",
        &[],
    )
    .await;
    assert_eq!(r.status, 200);
    assert_eq!(r.text(), format!("{{\"result\":{v2_result}}}"));
    let after = state.compile_count.load(Ordering::SeqCst);
    assert_eq!(after, before + 1, "old version should compile lazily once");
    let _ = send_request(
        addr,
        "POST",
        "/v1/rules/conc/evaluate?version=2",
        b"{}",
        &[],
    )
    .await;
    assert_eq!(
        state.compile_count.load(Ordering::SeqCst),
        after,
        "second lazy evaluation should hit the cache"
    );
    srv.shutdown().await;
}

#[tokio::test]
async fn startup_skips_damaged_files_and_temp_leftovers() {
    let dir = temp_dir("damaged");
    let (_engine, state) = engine();
    let mut srv = TestServer::start(base_config(&dir), state).await;
    let addr = srv.addr;
    assert_eq!(put(addr, "r", "result:1").await.json()["version"], 1);
    let server = srv.server.take().unwrap();
    server.shutdown().await;
    drop(srv);

    // Create a truncated higher version and a leftover temp file.
    let rule_dir = dir.join("r");
    std::fs::write(rule_dir.join("2.json"), b"{\"version\":2").unwrap();
    std::fs::write(rule_dir.join(".tmp-leftover"), b"junk").unwrap();

    let (_engine, state2) = engine();
    let srv2 = TestServer::start(base_config(&dir), state2).await;
    let addr2 = srv2.addr;
    let r = run_rule(addr2, "r", b"{}").await;
    assert_eq!(r.status, 200);
    assert_eq!(r.text(), r#"{"result":1}"#);
    assert_eq!(
        send_request(addr2, "POST", "/v1/rules/r/evaluate?version=2", b"{}", &[])
            .await
            .status,
        404
    );
    assert_eq!(put(addr2, "r", "result:3").await.json()["version"], 3);
    srv2.shutdown().await;
}

#[tokio::test]
async fn http_shutdown_returns_code_zero_for_binary_on_signal() {
    // The real binary uses the placeholder engine; /healthz works without it.
    let exe = env!("CARGO_BIN_EXE_jsonatad");
    let dir = temp_dir("binsig");
    let mut port = 0u16;
    for _ in 0..50 {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        port = listener.local_addr().unwrap().port();
        drop(listener);
        if port != 0 {
            break;
        }
    }
    let mut child = std::process::Command::new(exe)
        .args([
            "--addr",
            &format!("127.0.0.1:{port}"),
            "--data-dir",
            dir.to_str().unwrap(),
        ])
        .stderr(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let addr: std::net::SocketAddr = format!("127.0.0.1:{port}").parse().unwrap();
    let mut ready = false;
    for _ in 0..100 {
        if let Ok(mut stream) = std::net::TcpStream::connect(addr) {
            use std::io::Write;
            let _ =
                stream.write_all(b"GET /healthz HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n");
            let mut buf = Vec::new();
            use std::io::Read;
            let _ = stream.read_to_end(&mut buf);
            if String::from_utf8_lossy(&buf).starts_with("HTTP/1.1 200") {
                ready = true;
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(ready, "binary did not become ready");
    let status = std::process::Command::new("kill")
        .args(["-TERM", &child.id().to_string()])
        .status()
        .unwrap();
    assert!(status.success());
    let deadline = std::time::Instant::now() + Duration::from_secs(3);
    let mut code = None;
    while std::time::Instant::now() < deadline {
        if let Ok(Some(status)) = child.try_wait() {
            code = Some(status.code());
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    if code.is_none() {
        let _ = child.kill();
    }
    let _ = child.wait();
    assert_eq!(code, Some(Some(0)));
    let _ = std::fs::remove_dir_all(&dir);
}
