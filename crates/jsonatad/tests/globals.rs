//! Global `--bindings` table tests against the real engine binary.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::io::Read;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use common::*;

fn free_port() -> u16 {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.local_addr().unwrap().port()
}

struct RealServer {
    child: Child,
    addr: SocketAddr,
    root: PathBuf,
}

impl Drop for RealServer {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

async fn start_real(bindings: Option<&Path>, extra_args: &[&str]) -> RealServer {
    let exe = env!("CARGO_BIN_EXE_jsonatad");
    let root = temp_dir("realglobals");
    let data_dir = root.join("data");
    std::fs::create_dir_all(&data_dir).unwrap();
    let port = free_port();
    let mut cmd = Command::new(exe);
    cmd.args([
        "--addr",
        &format!("127.0.0.1:{port}"),
        "--data-dir",
        data_dir.to_str().unwrap(),
    ]);
    if let Some(dir) = bindings {
        cmd.args(["--bindings", dir.to_str().unwrap()]);
    }
    cmd.args(extra_args);
    let child = cmd
        .stderr(Stdio::null())
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let addr: SocketAddr = format!("127.0.0.1:{port}").parse().unwrap();
    let mut server = RealServer { child, addr, root };
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Ok(Ok(mut stream)) = tokio::time::timeout(
            Duration::from_millis(200),
            tokio::net::TcpStream::connect(addr),
        )
        .await
        {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            if stream
                .write_all(b"GET /healthz HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n")
                .await
                .is_ok()
            {
                let mut out = Vec::new();
                let _ = stream.read_to_end(&mut out).await;
                if out.starts_with(b"HTTP/1.1 200") {
                    return server;
                }
            }
        }
        if let Ok(Some(status)) = server.child.try_wait() {
            panic!("real server exited early: {status}");
        }
        assert!(
            Instant::now() < deadline,
            "real server did not become healthy"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

fn run_refused(bindings: &Path) -> (Option<i32>, String) {
    let exe = env!("CARGO_BIN_EXE_jsonatad");
    let root = temp_dir("refused");
    let data_dir = root.join("data");
    std::fs::create_dir_all(&data_dir).unwrap();
    let mut child = Command::new(exe)
        .args([
            "--addr",
            "127.0.0.1:0",
            "--data-dir",
            data_dir.to_str().unwrap(),
            "--bindings",
            bindings.to_str().unwrap(),
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut code = None;
    while Instant::now() < deadline {
        if let Ok(Some(status)) = child.try_wait() {
            code = status.code();
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    if code.is_none() {
        let _ = child.kill();
    }
    let _ = child.wait();
    let mut stderr = String::new();
    if let Some(mut pipe) = child.stderr.take() {
        let _ = pipe.read_to_string(&mut stderr);
    }
    let _ = std::fs::remove_dir_all(&root);
    (code, stderr)
}

#[tokio::test]
async fn table_rule_concurrent_connections_and_request_binding_shadowing() {
    let root = temp_dir("tabletest");
    let bindings = root.join("bindings");
    std::fs::create_dir_all(&bindings).unwrap();
    std::fs::write(
        bindings.join("regions_map.json"),
        br#"{"CN":{"iso3":"CNC"},"US":{"iso3":"USA"},"AA":{"iso3":"AAA"}}"#,
    )
    .unwrap();
    let server = start_real(Some(&bindings), &[]).await;
    let addr = server.addr;
    assert_eq!(
        put(addr, "lookup", "$lookup($regions_map, code).iso3")
            .await
            .status,
        200
    );
    let r = run_rule(addr, "lookup", br#"{"code":"CN"}"#).await;
    assert_eq!(r.status, 200);
    assert_eq!(r.text(), r#"{"result":"CNC"}"#);
    let r = run_rule(addr, "lookup", br#"{"code":"US"}"#).await;
    assert_eq!(r.text(), r#"{"result":"USA"}"#);

    // Request bindings in POST /v1/evaluate shadow the global table.
    let shadow = br#"{"expression":"$lookup($regions_map, code).iso3","input":{"code":"CN"},"bindings":{"regions_map":{"CN":{"iso3":"SHADOW"}}}}"#;
    let r = send_request(addr, "POST", "/v1/evaluate", shadow, &[]).await;
    assert_eq!(r.status, 200);
    assert_eq!(r.text(), r#"{"result":"SHADOW"}"#);
    // The shadow was per request only; the global table is unchanged.
    let r = run_rule(addr, "lookup", br#"{"code":"CN"}"#).await;
    assert_eq!(r.text(), r#"{"result":"CNC"}"#);

    // Several connections evaluate a table rule at the same time.
    let mut tasks = Vec::new();
    for worker in 0..16u32 {
        let addr = server.addr;
        tasks.push(tokio::spawn(async move {
            for round in 0..6u32 {
                let (code, expected) = match (worker + round) % 3 {
                    0 => ("CN", r#"{"result":"CNC"}"#),
                    1 => ("US", r#"{"result":"USA"}"#),
                    _ => ("AA", r#"{"result":"AAA"}"#),
                };
                let input = format!("{{\"code\":\"{code}\"}}");
                let r = run_rule(addr, "lookup", input.as_bytes()).await;
                assert_eq!(r.status, 200);
                assert_eq!(r.text(), expected);
            }
        }));
    }
    for task in tasks {
        task.await.unwrap();
    }
    drop(server);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn start_refused_for_invalid_json_and_invalid_binding_name() {
    let root = temp_dir("badbindings");
    let bad_json = root.join("badjson");
    std::fs::create_dir_all(&bad_json).unwrap();
    std::fs::write(bad_json.join("broken.json"), b"{").unwrap();
    let (code, stderr) = run_refused(&bad_json);
    assert_eq!(code, Some(1), "stderr: {stderr}");
    assert!(stderr.contains("broken.json"), "stderr: {stderr}");
    assert!(stderr.contains("invalid JSON"), "stderr: {stderr}");

    let bad_name = root.join("badname");
    std::fs::create_dir_all(&bad_name).unwrap();
    std::fs::write(bad_name.join("bad-name.json"), b"{}").unwrap();
    let (code, stderr) = run_refused(&bad_name);
    assert_eq!(code, Some(1), "stderr: {stderr}");
    assert!(stderr.contains("bad-name.json"), "stderr: {stderr}");
    assert!(stderr.contains("invalid binding name"), "stderr: {stderr}");
    let _ = std::fs::remove_dir_all(&root);
}
