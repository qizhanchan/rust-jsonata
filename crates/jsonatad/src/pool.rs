//! Fixed OS worker threads with large stacks, a bounded queue, cancellation,
//! and panic isolation.

use std::collections::VecDeque;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, Once};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use tokio::sync::oneshot;

use crate::budget::BodyHold;
use crate::cache::CompiledCache;
use crate::engine::{Engine, EngineError, Limits};
use crate::logger::{LogValue, Logger};
use crate::metrics::{GlobalMetrics, RuleMetrics};
use crate::wire::encode_result_body;

/// Stack size for each evaluation worker thread (at least 64 MiB).
pub const WORKER_STACK_BYTES: usize = 64 << 20;

static PANIC_HOOK: Once = Once::new();

/// Suppresses the default panic hook on worker threads so panic payloads
/// (which could contain input data or expression text) never reach stderr.
/// The worker's `catch_unwind` logs a structured line without the payload.
fn install_worker_panic_hook() {
    PANIC_HOOK.call_once(|| {
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let is_worker = std::thread::current()
                .name()
                .is_some_and(|name| name.starts_with("jsonatad-worker-"));
            if !is_worker {
                previous(info);
            }
        }));
    });
}

/// Queue submission failure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QueueFull;

/// Error result from a worker job.
pub enum JobError {
    /// Error reported by the engine.
    Engine(EngineError),
    /// The worker caught a panic; the session was discarded.
    Panic,
    /// The worker channel failed or an internal invariant broke.
    Internal,
}

/// A completed job reply including how long it waited in the queue.
pub struct JobReply<T> {
    /// Job result.
    pub result: Result<T, JobError>,
    /// Time spent waiting in the bounded queue before a worker started.
    pub queue_wait: Duration,
}

/// Where an evaluation job obtains its compiled rule.
pub enum EvalSource<E: Engine> {
    /// Already compiled rule snapshot.
    Compiled(Arc<E::Rule>),
    /// Old version whose expression must be compiled on the worker.
    Lazy {
        /// Rule name (validated).
        name: String,
        /// Version number.
        version: u64,
        /// Expression source bytes.
        expression: Arc<[u8]>,
    },
}

enum JobKind<E: Engine> {
    Compile {
        expression: Arc<[u8]>,
        reply: oneshot::Sender<JobReply<Arc<E::Rule>>>,
    },
    Evaluate {
        source: EvalSource<E>,
        input: Vec<u8>,
        bindings: Option<Vec<u8>>,
        limits: Limits,
        metrics: Option<Arc<RuleMetrics>>,
        reply: oneshot::Sender<JobReply<Vec<u8>>>,
    },
}

struct Job<E: Engine> {
    id: u64,
    rule_label: Option<String>,
    submitted: Instant,
    kind: JobKind<E>,
    _hold: BodyHold,
}

impl<E: Engine> Job<E> {
    fn reply_closed(&self) -> bool {
        match &self.kind {
            JobKind::Compile { reply, .. } => reply.is_closed(),
            JobKind::Evaluate { reply, .. } => reply.is_closed(),
        }
    }
}

struct QueueState<E: Engine> {
    jobs: VecDeque<Job<E>>,
    closed: bool,
    next_id: u64,
}

struct PoolInner<E: Engine> {
    queue: Mutex<QueueState<E>>,
    cv: Condvar,
    capacity: usize,
    queue_len: AtomicUsize,
    engine: Arc<E>,
    cache: Arc<CompiledCache<E::Rule>>,
    metrics: Arc<GlobalMetrics>,
    logger: Logger,
}

fn lock_queue<'a, E: Engine>(
    result: Result<
        MutexGuard<'a, QueueState<E>>,
        std::sync::PoisonError<MutexGuard<'a, QueueState<E>>>,
    >,
) -> MutexGuard<'a, QueueState<E>> {
    match result {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

impl<E: Engine> PoolInner<E> {
    fn try_push(&self, mut job: Job<E>) -> Result<u64, QueueFull> {
        let mut guard = lock_queue(self.queue.lock());
        if guard.closed || guard.jobs.len() >= self.capacity {
            return Err(QueueFull);
        }
        let id = guard.next_id;
        guard.next_id = guard.next_id.wrapping_add(1).max(1);
        job.id = id;
        guard.jobs.push_back(job);
        self.queue_len.fetch_add(1, Ordering::Relaxed);
        self.cv.notify_one();
        Ok(id)
    }

    fn take(&self) -> Option<Job<E>> {
        let mut guard = lock_queue(self.queue.lock());
        loop {
            if let Some(job) = guard.jobs.pop_front() {
                self.queue_len.fetch_sub(1, Ordering::Relaxed);
                return Some(job);
            }
            if guard.closed {
                return None;
            }
            guard = match self.cv.wait(guard) {
                Ok(next) => next,
                Err(poisoned) => poisoned.into_inner(),
            };
        }
    }

    fn cancel(&self, id: u64) {
        let mut guard = lock_queue(self.queue.lock());
        if let Some(pos) = guard.jobs.iter().position(|j| j.id == id) {
            guard.jobs.remove(pos);
            self.queue_len.fetch_sub(1, Ordering::Relaxed);
        }
    }

    fn close(&self) {
        let mut guard = lock_queue(self.queue.lock());
        guard.closed = true;
        self.cv.notify_all();
    }
}

/// Shared worker pool handle.
pub struct Pool<E: Engine> {
    inner: Arc<PoolInner<E>>,
    handles: Mutex<Vec<JoinHandle<()>>>,
}

impl<E: Engine> Pool<E> {
    /// Starts `workers` OS threads, each owning its own engine session.
    pub fn start(
        engine: Arc<E>,
        cache: Arc<CompiledCache<E::Rule>>,
        metrics: Arc<GlobalMetrics>,
        logger: Logger,
        workers: usize,
        queue_capacity: usize,
    ) -> Result<Arc<Self>, String> {
        let inner = Arc::new(PoolInner {
            queue: Mutex::new(QueueState {
                jobs: VecDeque::new(),
                closed: false,
                next_id: 1,
            }),
            cv: Condvar::new(),
            capacity: queue_capacity.max(1),
            queue_len: AtomicUsize::new(0),
            engine,
            cache,
            metrics,
            logger,
        });
        install_worker_panic_hook();
        let mut handles = Vec::with_capacity(workers);
        for index in 0..workers {
            let worker_inner = inner.clone();
            let spawned = std::thread::Builder::new()
                .name(format!("jsonatad-worker-{index}"))
                .stack_size(WORKER_STACK_BYTES)
                .spawn(move || worker_loop(&worker_inner));
            match spawned {
                Ok(handle) => handles.push(handle),
                Err(e) => {
                    inner.close();
                    for handle in handles {
                        let _ = handle.join();
                    }
                    return Err(format!("cannot spawn worker thread: {e}"));
                }
            }
        }
        Ok(Arc::new(Self {
            inner,
            handles: Mutex::new(handles),
        }))
    }

    /// Returns the current number of queued jobs.
    pub fn queue_len(&self) -> usize {
        self.inner.queue_len.load(Ordering::Relaxed)
    }

    /// Submits a compile job without blocking.
    pub fn submit_compile(
        &self,
        expression: Arc<[u8]>,
        rule_label: Option<String>,
        hold: BodyHold,
    ) -> Result<JobHandle<E, Arc<E::Rule>>, QueueFull> {
        let (tx, rx) = oneshot::channel();
        let job = Job {
            id: 0,
            rule_label,
            submitted: Instant::now(),
            kind: JobKind::Compile {
                expression,
                reply: tx,
            },
            _hold: hold,
        };
        let id = self.inner.try_push(job)?;
        Ok(JobHandle {
            id,
            rx,
            inner: self.inner.clone(),
            armed: true,
        })
    }

    /// Submits an evaluation job without blocking.
    #[allow(clippy::too_many_arguments)]
    pub fn submit_evaluate(
        &self,
        source: EvalSource<E>,
        input: Vec<u8>,
        bindings: Option<Vec<u8>>,
        limits: Limits,
        metrics: Option<Arc<RuleMetrics>>,
        rule_label: Option<String>,
        hold: BodyHold,
    ) -> Result<JobHandle<E, Vec<u8>>, QueueFull> {
        let (tx, rx) = oneshot::channel();
        let job = Job {
            id: 0,
            rule_label,
            submitted: Instant::now(),
            kind: JobKind::Evaluate {
                source,
                input,
                bindings,
                limits,
                metrics,
                reply: tx,
            },
            _hold: hold,
        };
        let id = self.inner.try_push(job)?;
        Ok(JobHandle {
            id,
            rx,
            inner: self.inner.clone(),
            armed: true,
        })
    }

    /// Stops workers once the queue is drained.
    pub fn close(&self) {
        self.inner.close();
    }

    /// Closes the queue and waits at most `timeout` for worker threads to exit.
    pub fn join_with_timeout(&self, timeout: Duration) {
        self.close();
        let handles = match self.handles.lock() {
            Ok(mut guard) => std::mem::take(&mut *guard),
            Err(poisoned) => std::mem::take(&mut *poisoned.into_inner()),
        };
        if handles.is_empty() {
            return;
        }
        let (tx, rx) = std::sync::mpsc::sync_channel::<()>(1);
        let _ = std::thread::Builder::new()
            .name("jsonatad-join".into())
            .spawn(move || {
                for handle in handles {
                    let _ = handle.join();
                }
                let _ = tx.send(());
            });
        let _ = rx.recv_timeout(timeout);
    }
}

/// Handle to a submitted job. Dropping it while armed removes the job from
/// the queue if a worker has not taken it yet.
pub struct JobHandle<E: Engine, T> {
    id: u64,
    rx: oneshot::Receiver<JobReply<T>>,
    inner: Arc<PoolInner<E>>,
    armed: bool,
}

impl<E: Engine, T> JobHandle<E, T> {
    /// Waits for the job to finish. If this future is dropped, the job handle
    /// is dropped and the queued job (if still waiting) is removed.
    pub async fn wait(mut self) -> JobReply<T> {
        let selected = (&mut self.rx).await;
        self.armed = false;
        match selected {
            Ok(reply) => reply,
            Err(_) => JobReply {
                result: Err(JobError::Internal),
                queue_wait: Duration::ZERO,
            },
        }
    }
}

impl<E: Engine, T> Drop for JobHandle<E, T> {
    fn drop(&mut self) {
        if self.armed {
            self.inner.cancel(self.id);
        }
    }
}

struct ActiveGuard {
    global: Arc<GlobalMetrics>,
    rule: Option<Arc<RuleMetrics>>,
}

impl ActiveGuard {
    fn new(global: Arc<GlobalMetrics>, rule: Option<Arc<RuleMetrics>>) -> Self {
        global.inc_active();
        if let Some(rule) = &rule {
            rule.inc_active();
        }
        Self { global, rule }
    }
}

impl Drop for ActiveGuard {
    fn drop(&mut self) {
        self.global.dec_active();
        if let Some(rule) = &self.rule {
            rule.dec_active();
        }
    }
}

fn worker_loop<E: Engine>(inner: &PoolInner<E>) {
    let mut session: Option<E::Session> = None;
    while let Some(job) = inner.take() {
        if job.reply_closed() {
            continue;
        }
        let queue_wait = Instant::now().saturating_duration_since(job.submitted);
        let rule_label = job.rule_label.clone();
        match job.kind {
            JobKind::Compile { expression, reply } => {
                let outcome = catch_unwind(AssertUnwindSafe(|| inner.engine.compile(&expression)));
                let result = match outcome {
                    Ok(Ok(rule)) => Ok(rule),
                    Ok(Err(err)) => Err(JobError::Engine(err)),
                    Err(_) => {
                        session = None;
                        log_panic(&inner.logger, "compile", rule_label.as_deref());
                        Err(JobError::Panic)
                    }
                };
                let _ = reply.send(JobReply { result, queue_wait });
            }
            JobKind::Evaluate {
                source,
                input,
                bindings,
                limits,
                metrics,
                reply,
            } => {
                let active = ActiveGuard::new(inner.metrics.clone(), metrics);
                let outcome = catch_unwind(AssertUnwindSafe(|| -> Result<Vec<u8>, JobError> {
                    let rule = match source {
                        EvalSource::Compiled(rule) => rule,
                        EvalSource::Lazy {
                            name,
                            version,
                            expression,
                        } => {
                            if let Some(rule) = inner.cache.get(&name, version) {
                                rule
                            } else {
                                match inner.engine.compile(&expression) {
                                    Ok(rule) => {
                                        inner.cache.insert(&name, version, rule.clone());
                                        rule
                                    }
                                    Err(err) => return Err(JobError::Engine(err)),
                                }
                            }
                        }
                    };
                    if session.is_none() {
                        session = Some(inner.engine.new_session());
                    }
                    let Some(current) = session.as_mut() else {
                        return Err(JobError::Internal);
                    };
                    match inner
                        .engine
                        .evaluate(current, &rule, &input, bindings.as_deref(), limits)
                    {
                        Ok(result) => Ok(encode_result_body(result)),
                        Err(err) => Err(JobError::Engine(err)),
                    }
                }));
                drop(active);
                let result = match outcome {
                    Ok(result) => result,
                    Err(_) => {
                        session = None;
                        log_panic(&inner.logger, "evaluation", rule_label.as_deref());
                        Err(JobError::Panic)
                    }
                };
                let _ = reply.send(JobReply { result, queue_wait });
            }
        }
    }
}

fn log_panic(logger: &Logger, stage: &str, rule: Option<&str>) {
    let mut fields: Vec<(&str, LogValue<'_>)> = vec![("stage", LogValue::Str(stage))];
    if let Some(rule) = rule {
        fields.push(("rule", LogValue::Str(rule)));
    }
    // Never log the panic payload: it could contain input data or expression
    // text supplied to the engine.
    logger.error("worker panicked", &fields);
}
