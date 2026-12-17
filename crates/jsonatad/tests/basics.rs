//! Basic HTTP and rule lifecycle integration tests.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::*;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

#[tokio::test]
async fn rules_versions_get_list_delete_and_metrics() {
    let dir = temp_dir("basics");
    let cfg = base_config(&dir);
    let (_engine, state) = engine();
    let srv = TestServer::start(cfg, state.clone()).await;
    let addr = srv.addr;

    // Health GET and HEAD.
    let r = call(addr, "GET", "/healthz", b"").await;
    assert_eq!(r.status, 200);
    assert_eq!(r.text(), r#"{"status":"ok"}"#);
    assert_eq!(r.header("content-type"), Some("application/json"));
    assert_eq!(
        r.header("content-length")
            .map(|v| v.parse::<usize>().unwrap()),
        Some(r.body.len())
    );
    let r = call(addr, "HEAD", "/healthz", b"").await;
    assert_eq!(r.status, 200);
    assert!(r.body.is_empty());
    assert_eq!(r.header("content-length"), Some("15"));
    assert_eq!(r.header("content-type"), Some("application/json"));

    // PUT versions and idempotency.
    let r = put(addr, "Order", "echo").await;
    assert_eq!(r.status, 200);
    assert_eq!(r.json()["version"], 1);
    let r = put(addr, "Order", "echo").await;
    assert_eq!(r.json()["version"], 1);
    let r = put(addr, "Order", "result:2").await;
    assert_eq!(r.json()["version"], 2);
    assert_eq!(r.header("content-type"), Some("application/json"));

    // Compile ran on a worker thread, not a network thread.
    {
        let threads = state.compile_threads.lock().unwrap();
        assert!(!threads.is_empty());
        assert!(threads.iter().all(|t| t.starts_with("jsonatad-worker-")));
    }

    // GET latest and old version.
    let r = call(addr, "GET", "/v1/rules/Order", b"").await;
    assert_eq!(r.status, 200);
    assert_eq!(r.json()["name"], "Order");
    assert_eq!(r.json()["version"], 2);
    assert_eq!(r.json()["expression"], "result:2");
    let r = call(addr, "GET", "/v1/rules/Order?version=1", b"").await;
    assert_eq!(r.status, 200);
    assert_eq!(r.json()["version"], 1);
    assert_eq!(r.json()["latest_version"], 2);
    assert_eq!(r.json()["expression"], "echo");
    assert!(
        call(addr, "GET", "/v1/rules/Order?version=abc", b"")
            .await
            .status
            == 400
    );
    assert!(call(addr, "GET", "/v1/rules/missing", b"").await.status == 404);

    // Evaluate latest and old version (old version compiled lazily on worker).
    let before = state
        .compile_count
        .load(std::sync::atomic::Ordering::SeqCst);
    let r = run_rule(addr, "Order", b"{\"id\":589084071224307838838}").await;
    assert_eq!(r.status, 200);
    assert_eq!(r.text(), r#"{"result":2}"#);
    let r = send_request(
        addr,
        "POST",
        "/v1/rules/Order/evaluate?version=1",
        b"{\"id\":589084071224307838838}",
        &[],
    )
    .await;
    assert_eq!(r.status, 200);
    assert_eq!(r.text(), r#"{"result":{"id":589084071224307838838}}"#);
    let after_first = state
        .compile_count
        .load(std::sync::atomic::Ordering::SeqCst);
    assert_eq!(after_first, before + 1);
    let _ = send_request(
        addr,
        "POST",
        "/v1/rules/Order/evaluate?version=1",
        b"{}",
        &[],
    )
    .await;
    assert_eq!(
        state
            .compile_count
            .load(std::sync::atomic::Ordering::SeqCst),
        after_first,
        "cached old version must not be recompiled"
    );
    {
        let threads = state.eval_threads.lock().unwrap();
        assert!(threads.iter().all(|t| t.starts_with("jsonatad-worker-")));
    }

    // Undefined, evaluation error, input error.
    let r = put(addr, "undef", "undefined").await;
    assert_eq!(r.status, 200);
    let r = run_rule(addr, "undef", b"{}").await;
    assert_eq!(r.status, 200);
    assert_eq!(r.text(), "{}");
    assert!(!r.text().contains("result"));
    let r = put(addr, "bad", "error").await;
    assert_eq!(r.status, 200);
    let r = run_rule(addr, "bad", b"{}").await;
    assert_eq!(r.status, 422);
    let j = r.json();
    assert_eq!(j["error"]["code"], "T2001");
    assert_eq!(j["error"]["position"], 2);
    assert_eq!(j["error"]["token"], "+");
    let r = put(addr, "badinput", "input_error").await;
    assert_eq!(r.status, 200);
    let r = run_rule(addr, "badinput", b"{}").await;
    assert_eq!(r.status, 400);
    assert_eq!(r.json()["error"]["code"], "D2001");

    // Compile failure does not change the existing rule.
    let r = put(addr, "Order", "compile_error").await;
    assert_eq!(r.status, 400);
    let j = r.json();
    assert_eq!(j["error"]["code"], "S0207");
    assert_eq!(j["error"]["position"], 3);
    assert_eq!(j["error"]["token"], "(end)");
    let r = run_rule(addr, "Order", b"{}").await;
    assert_eq!(r.status, 200);
    assert_eq!(r.text(), r#"{"result":2}"#);
    assert_eq!(
        call(addr, "GET", "/v1/rules/compile_error", b"")
            .await
            .status,
        404
    );

    // Case variants stay distinct.
    let r = put(addr, "order", "result:3").await;
    assert_eq!(r.json()["version"], 1);
    assert_eq!(
        run_rule(addr, "order", b"{}").await.text(),
        r#"{"result":3}"#
    );
    assert_eq!(
        run_rule(addr, "Order", b"{}").await.text(),
        r#"{"result":2}"#
    );

    // List is sorted by name and includes both variants.
    let r = call(addr, "GET", "/v1/rules", b"").await;
    assert_eq!(r.status, 200);
    let list = r.json();
    let names: Vec<&str> = list["rules"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, vec!["Order", "bad", "badinput", "order", "undef"]);

    // Metrics: content type, per-rule labels, deletion removes series.
    let r = call(addr, "GET", "/metrics", b"").await;
    assert_eq!(r.status, 200);
    assert!(r.header("content-type").unwrap().starts_with("text/plain"));
    let metrics = r.text();
    assert!(metrics.contains("# TYPE jsonatad_requests_total counter"));
    assert!(metrics.contains("jsonatad_rule_requests_total{rule=\"Order\",status=\"200\"}"));
    assert!(metrics.contains("jsonatad_rule_duration_seconds_bucket{rule=\"Order\""));
    assert!(metrics.contains("jsonatad_active_evaluations{rule=\"Order\"} 0"));
    assert!(metrics.contains("jsonatad_queue_length 0"));
    assert!(!metrics.contains("rule=\"nope\""));
    let r = call(addr, "HEAD", "/metrics", b"").await;
    assert_eq!(r.status, 200);
    assert!(r.body.is_empty());
    assert!(
        r.header("content-length")
            .unwrap()
            .parse::<usize>()
            .unwrap()
            > 0
    );

    // Delete, 404, recreate continues version numbering.
    let r = call(addr, "DELETE", "/v1/rules/order", b"").await;
    assert_eq!(r.status, 200);
    assert_eq!(r.text(), r#"{"deleted":true}"#);
    assert_eq!(run_rule(addr, "order", b"{}").await.status, 404);
    assert_eq!(call(addr, "GET", "/v1/rules/order", b"").await.status, 404);
    assert_eq!(
        call(addr, "DELETE", "/v1/rules/order", b"").await.status,
        404
    );
    let metrics = call(addr, "GET", "/metrics", b"").await.text();
    assert!(!metrics.contains("rule=\"order\""));
    let r = put(addr, "order", "result:4").await;
    assert_eq!(r.json()["version"], 2);

    srv.shutdown().await;
}

#[tokio::test]
async fn debug_evaluate_bindings_and_envelopes() {
    let dir = temp_dir("debug");
    let cfg = base_config(&dir);
    let (_engine, state) = engine();
    let srv = TestServer::start(cfg, state).await;
    let addr = srv.addr;

    let body = br#"{"expression":"echo","input":{"a":9007199254740993}}"#;
    let r = send_request(addr, "POST", "/v1/evaluate", body, &[]).await;
    assert_eq!(r.status, 200);
    assert_eq!(r.text(), r#"{"result":{"a":9007199254740993}}"#);

    let body = br#"{"expression":"bindings","input":null,"bindings":{"x":589084071224307838838}}"#;
    let r = send_request(addr, "POST", "/v1/evaluate", body, &[]).await;
    assert_eq!(r.status, 200);
    assert_eq!(r.text(), r#"{"result":{"x":589084071224307838838}}"#);

    let r = send_request(
        addr,
        "POST",
        "/v1/evaluate",
        br#"{"expression":"echo"}"#,
        &[],
    )
    .await;
    assert_eq!(r.status, 200);
    assert_eq!(r.text(), "{}");

    for bad in [
        r#"{"expression":"1","inptu":1}"#.as_bytes(),
        br#"{"expression":"1","bindings":[]}"#,
        br#"{"expression":1}"#,
        br#"{"bindings":{}}"#,
        br#"{"expression":"1""#,
        b"",
    ] {
        let r = send_request(addr, "POST", "/v1/evaluate", bad, &[]).await;
        assert_eq!(r.status, 400, "body {:?}", String::from_utf8_lossy(bad));
        assert_eq!(r.header("content-type"), Some("application/json"));
    }

    // Lone surrogate escapes in the expression survive via jsonata-value.
    let body = br#"{"expression":"\uD800"}"#;
    let r = send_request(addr, "PUT", "/v1/rules/surrogate", body, &[]).await;
    assert_eq!(r.status, 200);
    let r = call(addr, "GET", "/v1/rules/surrogate", b"").await;
    assert_eq!(r.status, 200);
    assert!(r.text().contains("\\ud800") || r.text().contains("\\uD800"));

    srv.shutdown().await;
}

#[tokio::test]
async fn http_details_methods_names_keepalive_and_limits() {
    let dir = temp_dir("details");
    let mut cfg = base_config(&dir);
    cfg.max_expression = 16;
    cfg.max_body = 1024;
    cfg.eval_timeout = Duration::from_millis(250);
    cfg.eval_memory = 1024;
    let (_engine, state) = engine();
    let srv = TestServer::start(cfg, state).await;
    let addr = srv.addr;

    // Unknown paths and wrong methods.
    let r = call(addr, "GET", "/nope", b"").await;
    assert_eq!(r.status, 404);
    assert_eq!(r.json()["error"]["code"], "not_found");
    assert_eq!(r.header("content-type"), Some("application/json"));
    let r = call(addr, "POST", "/v1/rules/Order", b"{}").await;
    assert_eq!(r.status, 405);
    assert!(r.header("allow").unwrap().contains("PUT"));
    assert_eq!(r.json()["error"]["code"], "method_not_allowed");
    let r = call(addr, "GET", "/v1/rules/x/evaluate", b"").await;
    assert_eq!(r.status, 405);
    assert!(r.header("allow").unwrap().contains("POST"));
    let r = call(addr, "GET", "/v1/evaluate", b"").await;
    assert_eq!(r.status, 405);
    let r = call(addr, "POST", "/healthz", b"{}").await;
    assert_eq!(r.status, 405);
    assert_eq!(r.header("connection"), Some("close"));
    let r = call(addr, "POST", "/nope", b"{}").await;
    assert_eq!(r.status, 404);
    assert_eq!(r.header("connection"), Some("close"));

    // Names are validated before any path is built.
    let bad_names = [
        "..",
        ".",
        "%2e%2e",
        "a%2Fb",
        "..%2F..%2Fx",
        "a%00b",
        "a%0Ab",
        &"x".repeat(129),
        "%E4%B8%AD",
    ];
    for name in bad_names {
        let r = call(
            addr,
            "PUT",
            &format!("/v1/rules/{name}"),
            b"{\"expression\":\"1\"}",
        )
        .await;
        assert!(
            (400..500).contains(&r.status),
            "name {name} got {}",
            r.status
        );
    }
    let r = call(addr, "GET", "/v1/rules/", b"").await;
    assert_eq!(r.status, 400);
    assert_eq!(r.json()["error"]["code"], "invalid_name");

    // Expression size limit and request body limit.
    let r = put(addr, "long", "12345678901234567").await;
    assert_eq!(r.status, 400);
    assert_eq!(r.json()["error"]["code"], "expression_too_large");
    let big = vec![b'a'; 1024 + 1];
    let r = send_request(addr, "POST", "/v1/evaluate", &big, &[]).await;
    assert_eq!(r.status, 413);
    assert_eq!(r.json()["error"]["code"], "payload_too_large");
    assert_eq!(r.header("connection"), Some("close"));

    // Configured evaluation limits reach the engine.
    let r = put(addr, "lim", "limits").await;
    assert_eq!(r.status, 200);
    let r = run_rule(addr, "lim", b"{}").await;
    let j = r.json();
    assert_eq!(j["result"]["time_ms"], 250);
    assert_eq!(j["result"]["memory"], 1024);

    // Keep-alive after an error whose body was read.
    let mut stream = TcpStream::connect(addr).await.unwrap();
    let req1 = b"PUT /v1/rules/k HTTP/1.1\r\nHost: x\r\nContent-Length: 5\r\n\r\n{bad}";
    stream.write_all(req1).await.unwrap();
    let first = read_one(&mut stream).await;
    assert_eq!(first.status, 400);
    stream
        .write_all(b"GET /healthz HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n")
        .await
        .unwrap();
    let mut rest = Vec::new();
    stream.read_to_end(&mut rest).await.unwrap();
    let second = parse_response(&rest);
    assert_eq!(second.status, 200);

    // Unauthenticated / bad before body not applicable here; limits tested.
    srv.shutdown().await;
}

async fn read_one(stream: &mut TcpStream) -> HttpResponse {
    let mut buf = Vec::new();
    let head_end = loop {
        let mut tmp = [0u8; 1024];
        let n = stream.read(&mut tmp).await.unwrap();
        assert!(n > 0);
        buf.extend_from_slice(&tmp[..n]);
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break pos + 4;
        }
    };
    let head = std::str::from_utf8(&buf[..head_end]).unwrap();
    let content_length: usize = head
        .split("\r\n")
        .find_map(|line| {
            let (k, v) = line.split_once(':')?;
            k.eq_ignore_ascii_case("content-length")
                .then(|| v.trim().parse().unwrap())
        })
        .unwrap_or(0);
    while buf.len() < head_end + content_length {
        let mut tmp = [0u8; 1024];
        let n = stream.read(&mut tmp).await.unwrap();
        assert!(n > 0);
        buf.extend_from_slice(&tmp[..n]);
    }
    parse_response(&buf[..head_end + content_length])
}
