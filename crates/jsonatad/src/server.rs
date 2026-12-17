//! TCP listener, per-connection HTTP/1.1 driver, early-response lingering,
//! and graceful shutdown.

use std::convert::Infallible;
use std::fmt;
use std::future::Future;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use hyper::body::Incoming;
use hyper::server::conn::http1;
use hyper::service::Service;
use hyper::{Request, Response};
use hyper_util::rt::{TokioIo, TokioTimer};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;
use tokio::task::{JoinHandle, JoinSet};

use crate::config::Config;
use crate::engine::Engine;
use crate::handlers::App;
use crate::logger::Logger;
use crate::metrics::GlobalMetrics;
use crate::pool::Pool;
use crate::respond::FullBody;
use crate::store::{Store, StoreError};

/// Maximum time spent draining an early-rejected request body after FIN.
const LINGER_TIMEOUT: Duration = Duration::from_secs(1);
/// Maximum number of bytes drained from an early-rejected request body.
const LINGER_MAX_BYTES: usize = 1 << 20;

/// Startup errors for the HTTP server.
#[derive(Debug)]
pub enum ServerError {
    /// Invalid configuration.
    Config(String),
    /// Rule store could not be opened.
    Store(StoreError),
    /// Worker pool could not be started.
    Workers(String),
    /// Listener bind failed.
    Io(std::io::Error),
}

impl fmt::Display for ServerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Config(msg) => write!(f, "{msg}"),
            Self::Store(e) => write!(f, "{e}"),
            Self::Workers(msg) => write!(f, "{msg}"),
            Self::Io(e) => write!(f, "cannot listen: {e}"),
        }
    }
}

impl std::error::Error for ServerError {}

/// Per-connection flag telling the connection task to linger after an early
/// response whose request body was not consumed.
pub(crate) struct ConnContext {
    linger: AtomicBool,
}

impl ConnContext {
    fn new() -> Self {
        Self {
            linger: AtomicBool::new(false),
        }
    }

    /// Marks that the response closed the connection before reading the whole
    /// request body; the socket should send FIN and briefly drain inbounds.
    pub(crate) fn mark_linger(&self) {
        self.linger.store(true, Ordering::Release);
    }

    fn should_linger(&self) -> bool {
        self.linger.load(Ordering::Acquire)
    }
}

struct ConnService<E: Engine> {
    app: Arc<App<E>>,
    ctx: Arc<ConnContext>,
}

impl<E: Engine> Service<Request<Incoming>> for ConnService<E> {
    type Response = Response<FullBody>;
    type Error = Infallible;
    type Future = Pin<Box<dyn Future<Output = Result<Self::Response, Self::Error>> + Send>>;

    fn call(&self, req: Request<Incoming>) -> Self::Future {
        let app = self.app.clone();
        let ctx = self.ctx.clone();
        Box::pin(async move { Ok(app.handle(req, ctx).await) })
    }
}

async fn linger_after_early_response(mut stream: TcpStream) {
    // Send FIN after the complete response so the peer can finish reading it.
    let _ = stream.shutdown().await;
    let deadline = tokio::time::Instant::now() + LINGER_TIMEOUT;
    let mut buf = [0u8; 8192];
    let mut drained = 0usize;
    while drained < LINGER_MAX_BYTES {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            break;
        }
        let want = (LINGER_MAX_BYTES - drained).min(buf.len());
        match tokio::time::timeout(remaining, stream.read(&mut buf[..want])).await {
            Ok(Ok(0)) | Ok(Err(_)) | Err(_) => break,
            Ok(Ok(n)) => drained = drained.saturating_add(n),
        }
    }
}

async fn serve_connection<E: Engine>(
    io_stream: TcpStream,
    app: Arc<App<E>>,
    shutdown_rx: watch::Receiver<bool>,
) {
    let ctx = Arc::new(ConnContext::new());
    let service = ConnService {
        app: app.clone(),
        ctx: ctx.clone(),
    };
    let io = TokioIo::new(io_stream);
    let mut builder = http1::Builder::new();
    builder
        .timer(TokioTimer::new())
        .header_read_timeout(app.config.request_timeout);
    let connection = builder.serve_connection(io, service);
    let mut connection = Box::pin(connection);
    let mut shutdown = shutdown_rx;
    let mut shutting = *shutdown.borrow();
    loop {
        if shutting {
            connection.as_mut().graceful_shutdown();
            let _ = connection.as_mut().await;
            break;
        }
        tokio::select! {
            res = &mut connection => {
                let _ = res;
                break;
            }
            changed = shutdown.changed() => {
                if changed.is_err() || *shutdown.borrow() {
                    shutting = true;
                }
            }
        }
    }
    let parts = (*Pin::into_inner(connection)).into_parts();
    if ctx.should_linger() {
        let stream = parts.io.into_inner();
        // Lingering clients must not delay graceful shutdown, so the drain
        // runs detached from the connection set.
        tokio::spawn(linger_after_early_response(stream));
    }
}

async fn accept_loop<E: Engine>(
    listener: TcpListener,
    app: Arc<App<E>>,
    mut shutdown_rx: watch::Receiver<bool>,
    grace: Duration,
) {
    let mut connections: JoinSet<()> = JoinSet::new();
    loop {
        tokio::select! {
            biased;
            _ = wait_for_shutdown(&mut shutdown_rx) => break,
            res = listener.accept() => {
                match res {
                    Ok((stream, _peer)) => {
                        let app = app.clone();
                        let rx = shutdown_rx.clone();
                        connections.spawn(serve_connection(stream, app, rx));
                    }
                    Err(_) => {
                        tokio::time::sleep(Duration::from_millis(10)).await;
                    }
                }
            }
            res = connections.join_next(), if !connections.is_empty() => {
                let _ = res;
            }
        }
    }
    drop(listener);
    let deadline = tokio::time::Instant::now() + grace;
    let drain = async { while connections.join_next().await.is_some() {} };
    tokio::select! {
        _ = drain => {}
        _ = tokio::time::sleep_until(deadline) => {
            connections.abort_all();
        }
    }
}

async fn wait_for_shutdown(rx: &mut watch::Receiver<bool>) {
    loop {
        if *rx.borrow() {
            return;
        }
        if rx.changed().await.is_err() {
            return;
        }
    }
}

/// A running HTTP rule service bound to a socket.
pub struct Server<E: Engine> {
    local_addr: SocketAddr,
    app: Arc<App<E>>,
    shutdown_tx: watch::Sender<bool>,
    accept_task: Mutex<Option<JoinHandle<()>>>,
    grace: Duration,
    logger: Logger,
}

impl<E: Engine> Server<E> {
    /// Opens the store, spawns workers, binds the listener, and starts serving.
    pub async fn bind(engine: Arc<E>, config: Config, logger: Logger) -> Result<Self, ServerError> {
        config.validate().map_err(ServerError::Config)?;
        let data_dir = config.data_dir.clone();
        let keep = config.keep_versions;
        let max_expr = config.max_expression;
        let store_engine = engine.clone();
        let store_logger = logger.clone();
        let store = tokio::task::spawn_blocking(move || {
            Store::open(store_engine, &data_dir, keep, max_expr, store_logger)
        })
        .await
        .map_err(|_| ServerError::Workers("store task failed".into()))?
        .map_err(ServerError::Store)?;
        let metrics = Arc::new(GlobalMetrics::new());
        let pool = Pool::start(
            engine,
            store.cache(),
            metrics.clone(),
            logger.clone(),
            config.workers,
            config.queue,
        )
        .map_err(ServerError::Workers)?;
        let listener = TcpListener::bind(&config.addr)
            .await
            .map_err(ServerError::Io)?;
        let local_addr = listener.local_addr().map_err(ServerError::Io)?;
        let (shutdown_tx, shutdown_rx) = watch::channel(false);
        let grace = config.shutdown_grace;
        let app = Arc::new(App::new(
            config,
            Arc::new(store),
            pool,
            metrics,
            logger.clone(),
        ));
        let accept_app = app.clone();
        let accept_task = tokio::spawn(accept_loop(listener, accept_app, shutdown_rx, grace));
        Ok(Self {
            local_addr,
            app,
            shutdown_tx,
            accept_task: Mutex::new(Some(accept_task)),
            grace,
            logger,
        })
    }

    /// Returns the bound socket address (useful with port 0).
    pub fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }

    /// Stops accepting, gracefully closes in-flight connections within the
    /// configured grace period, and closes the worker pool.
    pub async fn shutdown(self) {
        let started = std::time::Instant::now();
        let _ = self.shutdown_tx.send(true);
        let handle = match self.accept_task.lock() {
            Ok(mut guard) => guard.take(),
            Err(poisoned) => poisoned.into_inner().take(),
        };
        if let Some(handle) = handle {
            let limit = self.grace.saturating_add(Duration::from_millis(100));
            let _ = tokio::time::timeout(limit, handle).await;
        }
        self.app.pool.close();
        let remaining = self.grace.saturating_sub(started.elapsed());
        self.app
            .pool
            .join_with_timeout(remaining.min(Duration::from_millis(50)));
        let remaining = self.grace.saturating_sub(started.elapsed());
        self.logger.flush(remaining.min(Duration::from_millis(200)));
    }
}
