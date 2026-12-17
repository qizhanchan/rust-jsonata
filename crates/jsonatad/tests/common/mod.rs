//! Shared test helpers and fake engine.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
#![allow(dead_code)]

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use jsonatad::{Config, Engine, EngineError, ErrorPhase, Limits, Logger, Server};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

pub struct Gate {
    state: Mutex<GateState>,
    cv: Condvar,
}

struct GateState {
    open: bool,
    waiting: usize,
}

impl Gate {
    pub fn new() -> Self {
        Self {
            state: Mutex::new(GateState {
                open: false,
                waiting: 0,
            }),
            cv: Condvar::new(),
        }
    }

    pub fn release(&self) {
        let mut guard = self.state.lock().unwrap();
        guard.open = true;
        self.cv.notify_all();
    }

    pub fn close(&self) {
        let mut guard = self.state.lock().unwrap();
        guard.open = false;
    }

    pub fn waiting(&self) -> usize {
        self.state.lock().unwrap().waiting
    }

    pub fn wait(&self) {
        let mut guard = self.state.lock().unwrap();
        guard.waiting += 1;
        while !guard.open {
            let (next, timeout) = self.cv.wait_timeout(guard, Duration::from_secs(5)).unwrap();
            guard = next;
            if timeout.timed_out() {
                break;
            }
        }
        guard.waiting -= 1;
    }
}

pub struct FakeSession {
    counter: u64,
    state: Arc<FakeState>,
    out: Vec<u8>,
}

impl Drop for FakeSession {
    fn drop(&mut self) {
        self.state.sessions_dropped.fetch_add(1, Ordering::SeqCst);
    }
}

pub struct FakeRule {
    expression: Vec<u8>,
}

pub struct FakeState {
    pub gate: Gate,
    pub compile_count: AtomicUsize,
    pub evaluate_count: AtomicUsize,
    pub sessions_created: AtomicUsize,
    pub sessions_dropped: AtomicUsize,
    pub compile_threads: Mutex<Vec<String>>,
    pub eval_threads: Mutex<Vec<String>>,
    pub last_limits: Mutex<Option<Limits>>,
}

impl FakeState {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            gate: Gate::new(),
            compile_count: AtomicUsize::new(0),
            evaluate_count: AtomicUsize::new(0),
            sessions_created: AtomicUsize::new(0),
            sessions_dropped: AtomicUsize::new(0),
            compile_threads: Mutex::new(Vec::new()),
            eval_threads: Mutex::new(Vec::new()),
            last_limits: Mutex::new(None),
        })
    }
}

pub struct FakeEngine {
    pub state: Arc<FakeState>,
}

impl FakeEngine {
    pub fn new(state: Arc<FakeState>) -> Arc<Self> {
        Arc::new(Self { state })
    }
}

pub fn engine() -> (Arc<FakeEngine>, Arc<FakeState>) {
    let state = FakeState::new();
    let engine = FakeEngine::new(state.clone());
    (engine, state)
}

impl Engine for FakeEngine {
    type Rule = FakeRule;
    type Session = FakeSession;

    fn compile(&self, expression: &[u8]) -> Result<Arc<Self::Rule>, EngineError> {
        self.state.compile_count.fetch_add(1, Ordering::SeqCst);
        if let Ok(mut threads) = self.state.compile_threads.lock() {
            threads.push(
                std::thread::current()
                    .name()
                    .unwrap_or("unnamed")
                    .to_string(),
            );
        }
        if expression == b"compile_panic" {
            panic!("fake compile panic");
        }
        if expression == b"compile_error" {
            return Err(EngineError {
                code: "S0207".into(),
                message: "Unexpected end of expression".into(),
                position: Some(3),
                token: Some("(end)".into()),
                phase: ErrorPhase::Compile,
            });
        }
        Ok(Arc::new(FakeRule {
            expression: expression.to_vec(),
        }))
    }

    fn new_session(&self) -> Self::Session {
        self.state.sessions_created.fetch_add(1, Ordering::SeqCst);
        FakeSession {
            counter: 0,
            state: self.state.clone(),
            out: Vec::new(),
        }
    }

    fn evaluate<'a>(
        &self,
        session: &'a mut Self::Session,
        rule: &Self::Rule,
        input: &[u8],
        bindings: Option<&[u8]>,
        limits: Limits,
    ) -> Result<Option<&'a [u8]>, EngineError> {
        self.state.evaluate_count.fetch_add(1, Ordering::SeqCst);
        if let Ok(mut threads) = self.state.eval_threads.lock() {
            threads.push(
                std::thread::current()
                    .name()
                    .unwrap_or("unnamed")
                    .to_string(),
            );
        }
        if let Ok(mut slot) = self.state.last_limits.lock() {
            *slot = Some(limits);
        }
        fn put<'a>(session: &'a mut FakeSession, bytes: &[u8]) -> Option<&'a [u8]> {
            session.out.clear();
            session.out.extend_from_slice(bytes);
            Some(&session.out[..])
        }
        let expr = rule.expression.as_slice();
        if expr == b"panic" {
            panic!("fake evaluation panic");
        }
        if expr == b"undefined" {
            return Ok(None);
        }
        if expr == b"error" {
            return Err(EngineError {
                code: "T2001".into(),
                message: "Number expected".into(),
                position: Some(2),
                token: Some("+".into()),
                phase: ErrorPhase::Evaluate,
            });
        }
        if expr == b"input_error" {
            return Err(EngineError {
                code: "D2001".into(),
                message: "invalid JSON".into(),
                position: Some(0),
                token: None,
                phase: ErrorPhase::Input,
            });
        }
        if let Some(rest) = expr.strip_prefix(b"sleep:") {
            let ms: u64 = std::str::from_utf8(rest)
                .ok()
                .and_then(|s| s.parse().ok())
                .unwrap_or(10);
            std::thread::sleep(Duration::from_millis(ms));
            return Ok(put(session, b"true"));
        }
        if expr == b"block" {
            self.state.gate.wait();
            return Ok(put(session, b"true"));
        }
        if expr == b"session" {
            session.counter += 1;
            let text = format!("{{\"n\":{}}}", session.counter);
            return Ok(put(session, text.as_bytes()));
        }
        if expr == b"bindings" {
            return match bindings {
                Some(b) => Ok(put(session, b)),
                None => Ok(None),
            };
        }
        if expr == b"limits" {
            let text = format!(
                "{{\"time_ms\":{},\"memory\":{}}}",
                limits.time.as_millis(),
                limits.memory
            );
            return Ok(put(session, text.as_bytes()));
        }
        if let Some(rest) = expr.strip_prefix(b"result:") {
            return Ok(put(session, rest));
        }
        // Default/echo: return the raw input bytes unchanged.
        if input.is_empty() {
            Ok(None)
        } else {
            Ok(put(session, input))
        }
    }
}

static DIR_SEQ: AtomicU64 = AtomicU64::new(0);

pub fn temp_dir(tag: &str) -> PathBuf {
    let n = DIR_SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("jsonatad-it-{tag}-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

pub fn base_config(dir: &std::path::Path) -> Config {
    Config::parse_args(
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
            "2s",
        ],
        None,
    )
    .unwrap()
}

pub struct TestServer {
    pub server: Option<Server<FakeEngine>>,
    pub addr: SocketAddr,
    pub state: Arc<FakeState>,
    pub dir: PathBuf,
}

impl TestServer {
    pub async fn start(config: Config, state: Arc<FakeState>) -> Self {
        let dir = config.data_dir.clone();
        let engine = FakeEngine::new(state.clone());
        let server = Server::bind(engine, config, Logger::new()).await.unwrap();
        let addr = server.local_addr();
        Self {
            server: Some(server),
            addr,
            state,
            dir,
        }
    }

    pub async fn shutdown(mut self) {
        if let Some(server) = self.server.take() {
            server.shutdown().await;
        }
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

pub struct HttpResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl HttpResponse {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }

    pub fn json(&self) -> serde_json::Value {
        serde_json::from_slice(&self.body).unwrap()
    }
}

pub fn parse_response(raw: &[u8]) -> HttpResponse {
    let split = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .expect("response has header terminator");
    let head = std::str::from_utf8(&raw[..split]).unwrap();
    let mut lines = head.split("\r\n");
    let status_line = lines.next().unwrap();
    let status: u16 = status_line
        .split_whitespace()
        .nth(1)
        .unwrap()
        .parse()
        .unwrap();
    let mut headers = Vec::new();
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            headers.push((k.trim().to_string(), v.trim().to_string()));
        }
    }
    HttpResponse {
        status,
        headers,
        body: raw[split + 4..].to_vec(),
    }
}

pub async fn send_request(
    addr: SocketAddr,
    method: &str,
    path: &str,
    body: &[u8],
    extra_headers: &[(&str, &str)],
) -> HttpResponse {
    let mut stream = TcpStream::connect(addr).await.unwrap();
    let mut req = Vec::new();
    req.extend_from_slice(format!("{method} {path} HTTP/1.1\r\n").as_bytes());
    req.extend_from_slice(b"Host: test\r\nConnection: close\r\n");
    if !body.is_empty() || matches!(method, "POST" | "PUT") {
        req.extend_from_slice(format!("Content-Length: {}\r\n", body.len()).as_bytes());
    }
    for (k, v) in extra_headers {
        req.extend_from_slice(format!("{k}: {v}\r\n").as_bytes());
    }
    req.extend_from_slice(b"\r\n");
    req.extend_from_slice(body);
    stream.write_all(&req).await.unwrap();
    let mut out = Vec::new();
    stream.read_to_end(&mut out).await.unwrap();
    parse_response(&out)
}

pub fn call(
    addr: SocketAddr,
    method: &str,
    path: &str,
    body: &[u8],
) -> impl std::future::Future<Output = HttpResponse> {
    send_request(addr, method, path, body, &[])
}

pub async fn put(addr: SocketAddr, name: &str, expression: &str) -> HttpResponse {
    let body = serde_json::json!({"expression": expression}).to_string();
    send_request(
        addr,
        "PUT",
        &format!("/v1/rules/{name}"),
        body.as_bytes(),
        &[],
    )
    .await
}

pub async fn run_rule(addr: SocketAddr, name: &str, input: &[u8]) -> HttpResponse {
    send_request(
        addr,
        "POST",
        &format!("/v1/rules/{name}/evaluate"),
        input,
        &[],
    )
    .await
}

pub async fn raw_exchange(addr: SocketAddr, request: &[u8], timeout: Duration) -> Vec<u8> {
    let mut stream = TcpStream::connect(addr).await.unwrap();
    stream.write_all(request).await.unwrap();
    let mut out = Vec::new();
    let mut buf = [0u8; 4096];
    let result = tokio::time::timeout(timeout, async {
        loop {
            match stream.read(&mut buf).await {
                Ok(0) => break,
                Ok(n) => out.extend_from_slice(&buf[..n]),
                Err(_) => break,
            }
        }
    })
    .await;
    let _ = result;
    out
}

pub async fn wait_until<F>(mut check: F, timeout: Duration) -> bool
where
    F: FnMut() -> bool,
{
    let deadline = std::time::Instant::now() + timeout;
    while std::time::Instant::now() < deadline {
        if check() {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    check()
}
