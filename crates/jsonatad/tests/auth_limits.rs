//! Auth, body limit, and timeout integration tests.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::*;
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

fn config_with(
    dir: &std::path::Path,
    token: Option<&str>,
    request_timeout: &str,
    max_body: &str,
) -> jsonatad::Config {
    jsonatad::Config::parse_args(
        [
            "jsonatad",
            "--addr",
            "127.0.0.1:0",
            "--data-dir",
            dir.to_str().unwrap(),
            "--workers",
            "2",
            "--queue",
            "8",
            "--eval-timeout",
            "2s",
            "--request-timeout",
            request_timeout,
            "--max-body",
            max_body,
        ],
        token.map(str::to_string),
    )
    .unwrap()
}

#[tokio::test]
async fn bearer_auth_checked_from_head_before_body() {
    let dir = temp_dir("auth");
    let cfg = config_with(&dir, Some("secret-token-123"), "2s", "40M");
    let (_engine, state) = engine();
    let srv = TestServer::start(cfg, state).await;
    let addr = srv.addr;

    assert_eq!(call(addr, "GET", "/healthz", b"").await.status, 200);
    for (name, header) in [
        ("none", None),
        ("wrong", Some("Bearer x")),
        ("prefix", Some("Bearer secret-token-12")),
        ("longer", Some("Bearer secret-token-123a")),
        ("scheme", Some("Basic secret-token-123")),
    ] {
        for path in ["/v1/rules", "/metrics"] {
            let headers: Vec<(&str, &str)> = match header {
                Some(v) => vec![("Authorization", v)],
                None => vec![],
            };
            let r = send_request(addr, "GET", path, b"", &headers).await;
            assert_eq!(r.status, 401, "{name} {path}");
            assert_eq!(r.json()["error"]["code"], "unauthorized");
            assert_eq!(r.header("www-authenticate"), Some("Bearer"));
            assert_eq!(r.header("content-type"), Some("application/json"));
        }
    }
    let r = send_request(
        addr,
        "GET",
        "/v1/rules",
        b"",
        &[("Authorization", "Bearer secret-token-123")],
    )
    .await;
    assert_eq!(r.status, 200);
    let r = send_request(
        addr,
        "PUT",
        "/v1/rules/a",
        br#"{"expression":"result:1"}"#,
        &[("Authorization", "Bearer secret-token-123")],
    )
    .await;
    assert_eq!(r.status, 200);

    // Unauthenticated client with a huge declared body is answered at once
    // without sending any body bytes.
    let req = format!(
        "POST /v1/evaluate HTTP/1.1\r\nHost: x\r\nContent-Length: {}\r\n\r\n",
        40 * 1024 * 1024
    );
    let started = Instant::now();
    let out = tokio::time::timeout(
        Duration::from_secs(1),
        raw_exchange(addr, req.as_bytes(), Duration::from_millis(800)),
    )
    .await
    .expect("401 should be immediate");
    let elapsed = started.elapsed();
    assert!(elapsed < Duration::from_millis(800), "elapsed {elapsed:?}");
    let r = parse_response(&out);
    assert_eq!(r.status, 401);
    assert_eq!(r.header("connection"), Some("close"));

    // Several simultaneous unauthenticated huge declared bodies all get 401.
    let futures: Vec<_> = (0..8)
        .map(|_| {
            let req = req.clone();
            async move {
                let out = raw_exchange(addr, req.as_bytes(), Duration::from_millis(800)).await;
                parse_response(&out).status
            }
        })
        .collect();
    let statuses = tokio::time::timeout(Duration::from_secs(2), async {
        let mut out = Vec::new();
        for f in futures {
            out.push(f.await);
        }
        out
    })
    .await
    .unwrap();
    assert!(statuses.iter().all(|s| *s == 401), "{statuses:?}");

    srv.shutdown().await;
}

#[tokio::test]
async fn body_limit_rejects_declared_and_chunked_streams() {
    let dir = temp_dir("bodylimit");
    let cfg = config_with(&dir, None, "2s", "1024");
    let (_engine, state) = engine();
    let srv = TestServer::start(cfg, state).await;
    let addr = srv.addr;

    // Declared Content-Length over the limit: 413 before any body is sent.
    let req = "POST /v1/evaluate HTTP/1.1\r\nHost: x\r\nContent-Length: 2048\r\n\r\n";
    let started = Instant::now();
    let out = tokio::time::timeout(
        Duration::from_secs(1),
        raw_exchange(addr, req.as_bytes(), Duration::from_millis(800)),
    )
    .await
    .expect("413 should be immediate");
    assert!(started.elapsed() < Duration::from_millis(800));
    let r = parse_response(&out);
    assert_eq!(r.status, 413);
    assert_eq!(r.json()["error"]["code"], "payload_too_large");
    assert_eq!(r.header("connection"), Some("close"));

    // Chunked body over the limit is stopped as soon as it exceeds it.
    let mut chunked = Vec::new();
    chunked.extend_from_slice(
        b"POST /v1/evaluate HTTP/1.1\r\nHost: x\r\nTransfer-Encoding: chunked\r\n\r\n",
    );
    chunked.extend_from_slice(b"800\r\n");
    chunked.extend_from_slice(&vec![b'a'; 2048]);
    chunked.extend_from_slice(b"\r\n0\r\n\r\n");
    let out = tokio::time::timeout(
        Duration::from_secs(1),
        raw_exchange(addr, &chunked, Duration::from_millis(800)),
    )
    .await
    .expect("chunked 413 should be quick");
    let r = parse_response(&out);
    assert_eq!(r.status, 413);
    assert_eq!(r.header("connection"), Some("close"));

    // Exact-limit body is accepted (JSON echo on debug endpoint).
    let mut body = br#"{"expression":"echo"}"#.to_vec();
    assert!(body.len() < 1024);
    body.resize(1024, b' ');
    let mut exact = Vec::new();
    exact.extend_from_slice(
        b"POST /v1/evaluate HTTP/1.1\r\nHost: x\r\nContent-Length: 1024\r\n\r\n",
    );
    exact.extend_from_slice(&body);
    let out = tokio::time::timeout(
        Duration::from_secs(2),
        raw_exchange(addr, &exact, Duration::from_secs(1)),
    )
    .await
    .unwrap();
    assert_eq!(parse_response(&out).status, 200);

    srv.shutdown().await;
}

#[tokio::test]
async fn slow_headers_and_slow_body_are_timed_out() {
    let dir = temp_dir("slow");
    let cfg = config_with(&dir, None, "250ms", "40M");
    let (_engine, state) = engine();
    let srv = TestServer::start(cfg, state).await;
    let addr = srv.addr;

    // Incomplete headers are closed after the header timeout.
    let started = Instant::now();
    let partial = b"GET /healthz HTTP/1.1\r\nHost:";
    let out = tokio::time::timeout(
        Duration::from_secs(2),
        raw_exchange(addr, partial, Duration::from_secs(2)),
    )
    .await
    .unwrap();
    let elapsed = started.elapsed();
    assert!(
        elapsed < Duration::from_millis(1200),
        "slow header took {elapsed:?}"
    );
    let _ = out; // hyper may send 408 or simply close.

    // One byte every 50 ms on the body: the whole-body deadline closes it.
    let mut stream = TcpStream::connect(addr).await.unwrap();
    stream
        .write_all(b"POST /v1/evaluate HTTP/1.1\r\nHost: x\r\nContent-Length: 20\r\n\r\n")
        .await
        .unwrap();
    let (mut reader, mut writer) = stream.into_split();
    let writer_task = tokio::spawn(async move {
        for _ in 0..20 {
            if writer.write_all(b"a").await.is_err() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    });
    let started = Instant::now();
    let mut out = Vec::new();
    let read = tokio::time::timeout(Duration::from_secs(2), async {
        let mut buf = [0u8; 1024];
        loop {
            match reader.read(&mut buf).await {
                Ok(0) | Err(_) => break,
                Ok(n) => out.extend_from_slice(&buf[..n]),
            }
        }
    })
    .await;
    let elapsed = started.elapsed();
    writer_task.abort();
    assert!(read.is_ok(), "connection held past timeout");
    assert!(
        elapsed < Duration::from_millis(1200),
        "slow body took {elapsed:?}"
    );
    if !out.is_empty() {
        let r = parse_response(&out);
        assert_eq!(r.status, 408);
    }

    srv.shutdown().await;
}

#[test]
fn binary_logs_are_json_lines_and_never_contain_the_token() {
    use std::io::{Read, Write};
    let exe = env!("CARGO_BIN_EXE_jsonatad");
    let dir = temp_dir("binlog");
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    let token = "super-secret-token-value";
    let mut child = std::process::Command::new(exe)
        .args([
            "--addr",
            &format!("127.0.0.1:{port}"),
            "--data-dir",
            dir.to_str().unwrap(),
        ])
        .env("JSONATAD_TOKEN", token)
        .stderr(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let addr: std::net::SocketAddr = format!("127.0.0.1:{port}").parse().unwrap();
    let mut ready = false;
    for _ in 0..100 {
        if let Ok(mut s) = std::net::TcpStream::connect(addr)
            && s.write_all(b"GET /healthz HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n")
                .is_ok()
        {
            let mut buf = Vec::new();
            let _ = s.read_to_end(&mut buf);
            if String::from_utf8_lossy(&buf).starts_with("HTTP/1.1 200") {
                ready = true;
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(ready);
    // Request with a wrong bearer token; neither it nor the real token may be logged.
    let mut s = std::net::TcpStream::connect(addr).unwrap();
    s.write_all(
        b"GET /v1/rules HTTP/1.1\r\nHost: x\r\nAuthorization: Bearer wrong-header-value\r\nConnection: close\r\n\r\n",
    )
    .unwrap();
    let mut buf = Vec::new();
    s.read_to_end(&mut buf).unwrap();
    assert!(String::from_utf8_lossy(&buf).starts_with("HTTP/1.1 401"));
    let status = std::process::Command::new("kill")
        .args(["-TERM", &child.id().to_string()])
        .status()
        .unwrap();
    assert!(status.success());
    let deadline = std::time::Instant::now() + Duration::from_secs(3);
    let mut exit_code = None;
    while std::time::Instant::now() < deadline {
        if let Ok(Some(st)) = child.try_wait() {
            exit_code = st.code();
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    if exit_code.is_none() {
        let _ = child.kill();
    }
    let _ = child.wait();
    assert_eq!(exit_code, Some(0));
    let mut stderr = String::new();
    if let Some(mut pipe) = child.stderr.take() {
        let _ = pipe.read_to_string(&mut stderr);
    }
    assert!(!stderr.is_empty());
    assert!(!stderr.contains(token));
    assert!(!stderr.contains("wrong-header-value"));
    for line in stderr.lines().filter(|l| !l.trim().is_empty()) {
        let parsed: serde_json::Value = serde_json::from_str(line).unwrap();
        assert!(parsed.get("msg").is_some());
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[derive(Clone, Copy)]
enum BodyWriter {
    Declared(usize),
    Chunked(usize),
}

async fn read_complete_response(
    stream: &mut tokio::net::tcp::OwnedReadHalf,
) -> Result<HttpResponse, String> {
    let mut buf = Vec::new();
    let mut tmp = [0u8; 8192];
    let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
    loop {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            return Err("timeout".into());
        }
        let n = tokio::time::timeout(remaining, stream.read(&mut tmp))
            .await
            .map_err(|_| "read timeout".to_string())?
            .map_err(|e| e.to_string())?;
        if n == 0 {
            return Err("eof before complete response".into());
        }
        buf.extend_from_slice(&tmp[..n]);
        if let Some(head_end) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            let head = std::str::from_utf8(&buf[..head_end]).map_err(|e| e.to_string())?;
            let content_length = head
                .split("\r\n")
                .find_map(|line| {
                    let (k, v) = line.split_once(':')?;
                    k.eq_ignore_ascii_case("content-length")
                        .then(|| v.trim().parse::<usize>().ok())
                        .flatten()
                })
                .unwrap_or(0);
            let total = head_end + 4 + content_length;
            if buf.len() >= total {
                return Ok(parse_response(&buf[..total]));
            }
        }
    }
}

async fn client_keep_writing(
    addr: std::net::SocketAddr,
    head: Vec<u8>,
    body: BodyWriter,
) -> Result<HttpResponse, String> {
    let stream = TcpStream::connect(addr).await.map_err(|e| e.to_string())?;
    let (mut reader, mut writer) = stream.into_split();
    writer.write_all(&head).await.map_err(|e| e.to_string())?;
    let writer_task = tokio::spawn(async move {
        let chunk = vec![b'a'; 64 * 1024];
        match body {
            BodyWriter::Declared(total) => {
                let mut sent = 0usize;
                while sent < total {
                    let n = (total - sent).min(chunk.len());
                    if writer.write_all(&chunk[..n]).await.is_err() {
                        break;
                    }
                    sent += n;
                }
            }
            BodyWriter::Chunked(total) => {
                let mut sent = 0usize;
                while sent < total {
                    let n = (total - sent).min(chunk.len());
                    if writer
                        .write_all(format!("{n:x}\r\n").as_bytes())
                        .await
                        .is_err()
                    {
                        break;
                    }
                    if writer.write_all(&chunk[..n]).await.is_err() {
                        break;
                    }
                    if writer.write_all(b"\r\n").await.is_err() {
                        break;
                    }
                    sent += n;
                }
                let _ = writer.write_all(b"0\r\n\r\n").await;
            }
        }
    });
    let result = read_complete_response(&mut reader).await;
    writer_task.abort();
    result
}

async fn run_early_clients(
    addr: std::net::SocketAddr,
    head: String,
    body: BodyWriter,
    expected: u16,
) {
    let mut set = tokio::task::JoinSet::new();
    for _ in 0..100 {
        let head = head.as_bytes().to_vec();
        set.spawn(async move { client_keep_writing(addr, head, body).await });
    }
    let mut failures = Vec::new();
    let mut ok = 0usize;
    while let Some(joined) = set.join_next().await {
        match joined {
            Ok(Ok(resp)) if resp.status == expected => {
                let text = resp.text();
                if text.starts_with("{\"error\":{") && text.ends_with('}') {
                    ok += 1;
                } else {
                    failures.push(format!("bad body: {text}"));
                }
            }
            Ok(Ok(resp)) => failures.push(format!("status {} body {}", resp.status, resp.text())),
            Ok(Err(e)) => failures.push(e),
            Err(e) => failures.push(e.to_string()),
        }
    }
    assert_eq!(
        ok,
        100,
        "expected 100 complete {expected} responses, failures: {:?}",
        &failures[..failures.len().min(5)]
    );
    assert!(failures.is_empty());
}

#[tokio::test]
async fn early_rejections_deliver_complete_response_to_100_writers() {
    let dir = temp_dir("linger401");
    let cfg = config_with(&dir, Some("secret-token"), "2s", "40M");
    let (_engine, state) = engine();
    let srv = TestServer::start(cfg, state).await;
    let addr = srv.addr;
    let head = format!(
        "POST /v1/evaluate HTTP/1.1\r\nHost: x\r\nAuthorization: Bearer wrong\r\nContent-Length: {}\r\n\r\n",
        40 * 1024 * 1024
    );
    run_early_clients(addr, head, BodyWriter::Declared(40 * 1024 * 1024), 401).await;
    srv.shutdown().await;

    let dir = temp_dir("linger413");
    let cfg = config_with(&dir, None, "2s", "64K");
    let (_engine, state) = engine();
    let srv = TestServer::start(cfg, state).await;
    let addr = srv.addr;
    let head = format!(
        "POST /v1/evaluate HTTP/1.1\r\nHost: x\r\nContent-Length: {}\r\n\r\n",
        40 * 1024 * 1024
    );
    run_early_clients(addr, head, BodyWriter::Declared(40 * 1024 * 1024), 413).await;
    let head =
        "POST /v1/evaluate HTTP/1.1\r\nHost: x\r\nTransfer-Encoding: chunked\r\n\r\n".to_string();
    run_early_clients(addr, head, BodyWriter::Chunked(40 * 1024 * 1024), 413).await;
    srv.shutdown().await;
}
