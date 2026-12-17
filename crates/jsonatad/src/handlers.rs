//! HTTP routing and endpoint handlers.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::time::{Duration, Instant};

use hyper::Request;
use hyper::Response;
use hyper::body::Incoming;
use hyper::header::CONNECTION;

use crate::body::{read_request_body, request_has_body};
use crate::budget::{BodyHold, InFlightBudget};
use crate::config::Config;
use crate::engine::{Engine, ErrorPhase, Limits};
use crate::logger::{LogValue, Logger};
use crate::metrics::{GlobalMetrics, RuleMetrics, render as render_metrics};
use crate::pool::{EvalSource, JobError, Pool, QueueFull};
use crate::respond::{ExtraHeaders, FullBody, Responder, WireError};
use crate::server::ConnContext;
use crate::store::{Acquired, Store, StoreError};
use crate::wire::{
    decode_rule_path_segment, encode_rule_body, encode_rule_list, encode_version_body,
    parse_debug_body, parse_put_body, parse_version_query,
};

struct ReqRecord {
    rule: Option<String>,
    metric_rule: Option<Arc<RuleMetrics>>,
    version: Option<u64>,
    status: Option<u16>,
    code: Option<String>,
    queue_wait: Duration,
}

impl Default for ReqRecord {
    fn default() -> Self {
        Self {
            rule: None,
            metric_rule: None,
            version: None,
            status: None,
            code: None,
            queue_wait: Duration::ZERO,
        }
    }
}

/// Shared application state used by every connection.
pub struct App<E: Engine> {
    pub(crate) config: Arc<Config>,
    pub(crate) store: Arc<Store<E>>,
    pub(crate) pool: Arc<Pool<E>>,
    pub(crate) metrics: Arc<GlobalMetrics>,
    pub(crate) logger: Logger,
    budget: Arc<InFlightBudget>,
}

impl<E: Engine> App<E> {
    /// Creates the shared application state.
    pub fn new(
        config: Config,
        store: Arc<Store<E>>,
        pool: Arc<Pool<E>>,
        metrics: Arc<GlobalMetrics>,
        logger: Logger,
    ) -> Self {
        let budget = InFlightBudget::new(config.max_inflight_bytes);
        Self {
            config: Arc::new(config),
            store,
            pool,
            metrics,
            logger,
            budget,
        }
    }

    fn ok_json(
        &self,
        responder: Responder,
        rec: &mut ReqRecord,
        status: u16,
        body: Vec<u8>,
        close: bool,
    ) -> Response<FullBody> {
        rec.status = Some(status);
        responder.json(status, body, close)
    }

    fn fail(
        &self,
        responder: Responder,
        rec: &mut ReqRecord,
        status: u16,
        err: WireError,
        close: bool,
        extra: ExtraHeaders,
    ) -> Response<FullBody> {
        rec.status = Some(status);
        rec.code = Some(err.code.clone());
        responder.error(status, &err, close, extra)
    }

    fn fail_body(
        &self,
        responder: Responder,
        rec: &mut ReqRecord,
        status: u16,
        err: WireError,
    ) -> Response<FullBody> {
        let extra = if status == 503 {
            ExtraHeaders::retry_after("1")
        } else {
            ExtraHeaders::none()
        };
        self.fail(responder, rec, status, err, true, extra)
    }

    /// Handles one HTTP request, records metrics, and writes one JSON log line.
    pub async fn handle(
        self: &Arc<Self>,
        req: Request<Incoming>,
        ctx: Arc<ConnContext>,
    ) -> Response<FullBody> {
        let start = Instant::now();
        let mut rec = ReqRecord::default();
        let response = self.route(req, &mut rec).await;
        if response
            .headers()
            .get(CONNECTION)
            .is_some_and(|v| v.as_bytes().eq_ignore_ascii_case(b"close"))
        {
            ctx.mark_linger();
        }
        let status = response.status().as_u16();
        let duration = start.elapsed();
        self.metrics.record_request(status, duration);
        if let Some(rule_metrics) = &rec.metric_rule {
            rule_metrics.record_request(status, duration);
        }
        let mut fields: Vec<(&str, LogValue<'_>)> = Vec::with_capacity(8);
        fields.push(("status", LogValue::UInt(u64::from(status))));
        fields.push((
            "duration_ms",
            LogValue::UInt(u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)),
        ));
        fields.push((
            "queue_ms",
            LogValue::UInt(u64::try_from(rec.queue_wait.as_millis()).unwrap_or(u64::MAX)),
        ));
        if let Some(rule) = rec.rule.as_deref() {
            fields.push(("rule", LogValue::Str(rule)));
        }
        if let Some(version) = rec.version {
            fields.push(("version", LogValue::UInt(version)));
        }
        if let Some(code) = rec.code.as_deref() {
            fields.push(("code", LogValue::Str(code)));
        }
        self.logger.info("request", &fields);
        response
    }

    async fn route(
        self: &Arc<Self>,
        req: Request<Incoming>,
        rec: &mut ReqRecord,
    ) -> Response<FullBody> {
        let head = req.method() == hyper::Method::HEAD;
        let responder = Responder::new(head);
        let method = req.method().clone();
        let path = req.uri().path().to_owned();
        let query = req.uri().query().map(str::to_owned);
        let has_body = request_has_body(&req);

        if path == "/healthz" {
            if method == hyper::Method::GET || method == hyper::Method::HEAD {
                return self.ok_json(
                    responder,
                    rec,
                    200,
                    b"{\"status\":\"ok\"}".to_vec(),
                    has_body,
                );
            }
            return self.fail(
                responder,
                rec,
                405,
                WireError::new("method_not_allowed", "method not allowed"),
                has_body,
                ExtraHeaders::allow("GET, HEAD"),
            );
        }

        if !self.config.token.check(req.headers()) {
            return self.fail(
                responder,
                rec,
                401,
                WireError::new("unauthorized", "missing or invalid bearer token"),
                has_body,
                ExtraHeaders::www_authenticate(),
            );
        }

        if path == "/metrics" {
            if method == hyper::Method::GET || method == hyper::Method::HEAD {
                let rules = self.store.metrics_rules();
                let body = render_metrics(
                    &self.metrics,
                    self.pool.queue_len(),
                    self.budget.used(),
                    self.logger.dropped_total(),
                    &rules,
                );
                rec.status = Some(200);
                return responder.raw(
                    200,
                    "text/plain; version=0.0.4; charset=utf-8",
                    body.into_bytes(),
                    has_body,
                    ExtraHeaders::none(),
                );
            }
            return self.fail(
                responder,
                rec,
                405,
                WireError::new("method_not_allowed", "method not allowed"),
                has_body,
                ExtraHeaders::allow("GET, HEAD"),
            );
        }

        if path == "/v1/evaluate" {
            if method != hyper::Method::POST {
                return self.fail(
                    responder,
                    rec,
                    405,
                    WireError::new("method_not_allowed", "method not allowed"),
                    has_body,
                    ExtraHeaders::allow("POST"),
                );
            }
            return self.handle_debug(req, responder, rec).await;
        }

        if path == "/v1/rules" {
            if method == hyper::Method::GET || method == hyper::Method::HEAD {
                let rules = self.store.list();
                let body = encode_rule_list(&rules);
                return self.ok_json(responder, rec, 200, body, has_body);
            }
            return self.fail(
                responder,
                rec,
                405,
                WireError::new("method_not_allowed", "method not allowed"),
                has_body,
                ExtraHeaders::allow("GET, HEAD"),
            );
        }

        if let Some(rest) = path.strip_prefix("/v1/rules/") {
            if let Some(name_raw) = rest.strip_suffix("/evaluate") {
                let Some(name) = decode_rule_path_segment(name_raw) else {
                    return self.fail(
                        responder,
                        rec,
                        400,
                        WireError::new("invalid_name", "invalid rule name"),
                        has_body,
                        ExtraHeaders::none(),
                    );
                };
                rec.rule = Some(name.clone());
                if method != hyper::Method::POST {
                    return self.fail(
                        responder,
                        rec,
                        405,
                        WireError::new("method_not_allowed", "method not allowed"),
                        has_body,
                        ExtraHeaders::allow("POST"),
                    );
                }
                return self
                    .handle_evaluate_rule(req, responder, rec, &name, query.as_deref())
                    .await;
            }
            let Some(name) = decode_rule_path_segment(rest) else {
                return self.fail(
                    responder,
                    rec,
                    400,
                    WireError::new("invalid_name", "invalid rule name"),
                    has_body,
                    ExtraHeaders::none(),
                );
            };
            rec.rule = Some(name.clone());
            return match method {
                hyper::Method::GET | hyper::Method::HEAD => {
                    self.handle_get(responder, rec, &name, query.as_deref(), has_body)
                }
                hyper::Method::PUT => self.handle_put(req, responder, rec, &name).await,
                hyper::Method::DELETE => self.handle_delete(responder, rec, &name, has_body).await,
                _ => self.fail(
                    responder,
                    rec,
                    405,
                    WireError::new("method_not_allowed", "method not allowed"),
                    has_body,
                    ExtraHeaders::allow("GET, HEAD, PUT, DELETE"),
                ),
            };
        }

        self.fail(
            responder,
            rec,
            404,
            WireError::new("not_found", "not found"),
            has_body,
            ExtraHeaders::none(),
        )
    }

    fn handle_get(
        &self,
        responder: Responder,
        rec: &mut ReqRecord,
        name: &str,
        query: Option<&str>,
        has_body: bool,
    ) -> Response<FullBody> {
        let version = match parse_version_query(query) {
            Ok(v) => v,
            Err(err) => return self.fail(responder, rec, 400, err, has_body, ExtraHeaders::none()),
        };
        let Some(info) = self.store.get(name, version) else {
            return self.fail(
                responder,
                rec,
                404,
                WireError::new("not_found", "rule not found"),
                has_body,
                ExtraHeaders::none(),
            );
        };
        rec.metric_rule = self.store.rule_metrics(name);
        rec.version = Some(info.version);
        let body = encode_rule_body(
            &info.name,
            info.version,
            info.latest_version,
            info.created_at,
            &info.expression,
        );
        self.ok_json(responder, rec, 200, body, has_body)
    }

    async fn handle_put(
        self: &Arc<Self>,
        req: Request<Incoming>,
        responder: Responder,
        rec: &mut ReqRecord,
        name: &str,
    ) -> Response<FullBody> {
        let (body, hold) = match read_request_body(
            req,
            self.config.max_body,
            self.config.request_timeout,
            &self.budget,
        )
        .await
        {
            Ok(result) => result,
            Err((status, err)) => return self.fail_body(responder, rec, status, err),
        };
        let expression = match parse_put_body(&body, self.config.max_expression) {
            Ok(expression) => Arc::<[u8]>::from(expression),
            Err(err) => return self.fail(responder, rec, 400, err, false, ExtraHeaders::none()),
        };
        drop(body);
        let compiled = match self
            .compile_on_worker(
                expression.clone(),
                Some(name.to_string()),
                hold.clone(),
                responder,
                rec,
            )
            .await
        {
            Ok(compiled) => compiled,
            Err(response) => return response,
        };
        let store = self.store.clone();
        let name_owned = name.to_string();
        let store_expr = expression;
        let join = tokio::task::spawn_blocking(move || {
            catch_unwind(AssertUnwindSafe(|| {
                store.put(&name_owned, &store_expr, compiled)
            }))
        })
        .await;
        drop(hold);
        match join {
            Ok(Ok(Ok(outcome))) => {
                rec.metric_rule = Some(outcome.metrics);
                rec.version = Some(outcome.version);
                let body = encode_version_body(outcome.version);
                self.ok_json(responder, rec, 200, body, false)
            }
            Ok(Ok(Err(StoreError::InvalidName))) => self.fail(
                responder,
                rec,
                400,
                WireError::new("invalid_name", "invalid rule name"),
                false,
                ExtraHeaders::none(),
            ),
            Ok(Ok(Err(StoreError::ExpressionTooLarge))) => self.fail(
                responder,
                rec,
                400,
                WireError::new("expression_too_large", "expression exceeds limit"),
                false,
                ExtraHeaders::none(),
            ),
            Ok(Ok(Err(err))) => {
                self.logger.warn(
                    "failed to store rule",
                    &[
                        ("rule", LogValue::Str(name)),
                        ("error", LogValue::Str(&err.to_string())),
                    ],
                );
                self.fail(
                    responder,
                    rec,
                    500,
                    WireError::internal(),
                    false,
                    ExtraHeaders::none(),
                )
            }
            _ => self.fail(
                responder,
                rec,
                500,
                WireError::internal(),
                false,
                ExtraHeaders::none(),
            ),
        }
    }

    async fn handle_delete(
        &self,
        responder: Responder,
        rec: &mut ReqRecord,
        name: &str,
        has_body: bool,
    ) -> Response<FullBody> {
        let store = self.store.clone();
        let name_owned = name.to_string();
        let join = tokio::task::spawn_blocking(move || {
            catch_unwind(AssertUnwindSafe(|| store.delete(&name_owned)))
        })
        .await;
        match join {
            Ok(Ok(Ok(Some(outcome)))) => {
                rec.metric_rule = Some(outcome.metrics);
                rec.version = Some(outcome.version);
                self.ok_json(
                    responder,
                    rec,
                    200,
                    b"{\"deleted\":true}".to_vec(),
                    has_body,
                )
            }
            Ok(Ok(Ok(None))) => self.fail(
                responder,
                rec,
                404,
                WireError::new("not_found", "rule not found"),
                has_body,
                ExtraHeaders::none(),
            ),
            Ok(Ok(Err(_))) => {
                self.logger
                    .warn("failed to delete rule", &[("rule", LogValue::Str(name))]);
                self.fail(
                    responder,
                    rec,
                    500,
                    WireError::internal(),
                    has_body,
                    ExtraHeaders::none(),
                )
            }
            _ => self.fail(
                responder,
                rec,
                500,
                WireError::internal(),
                has_body,
                ExtraHeaders::none(),
            ),
        }
    }

    async fn compile_on_worker(
        &self,
        expression: Arc<[u8]>,
        rule_label: Option<String>,
        hold: BodyHold,
        responder: Responder,
        rec: &mut ReqRecord,
    ) -> Result<Arc<E::Rule>, Response<FullBody>> {
        let handle = match self.pool.submit_compile(expression, rule_label, hold) {
            Ok(handle) => handle,
            Err(QueueFull) => {
                return Err(self.fail(
                    responder,
                    rec,
                    503,
                    WireError::new("queue_full", "evaluation queue is full"),
                    false,
                    ExtraHeaders::retry_after("1"),
                ));
            }
        };
        let reply = handle.wait().await;
        rec.queue_wait = rec.queue_wait.saturating_add(reply.queue_wait);
        match reply.result {
            Ok(rule) => Ok(rule),
            Err(JobError::Engine(err)) => {
                if err.phase == ErrorPhase::Compile {
                    Err(self.fail(
                        responder,
                        rec,
                        400,
                        WireError::from_engine(err),
                        false,
                        ExtraHeaders::none(),
                    ))
                } else {
                    Err(self.fail(
                        responder,
                        rec,
                        500,
                        WireError::internal(),
                        false,
                        ExtraHeaders::none(),
                    ))
                }
            }
            Err(JobError::Panic) | Err(JobError::Internal) => Err(self.fail(
                responder,
                rec,
                500,
                WireError::internal(),
                false,
                ExtraHeaders::none(),
            )),
        }
    }

    fn finish_eval(
        &self,
        result: Result<Vec<u8>, JobError>,
        responder: Responder,
        rec: &mut ReqRecord,
    ) -> Response<FullBody> {
        match result {
            Ok(body) => self.ok_json(responder, rec, 200, body, false),
            Err(JobError::Engine(err)) => match err.phase {
                ErrorPhase::Input => self.fail(
                    responder,
                    rec,
                    400,
                    WireError::from_engine(err),
                    false,
                    ExtraHeaders::none(),
                ),
                ErrorPhase::Evaluate => self.fail(
                    responder,
                    rec,
                    422,
                    WireError::from_engine(err),
                    false,
                    ExtraHeaders::none(),
                ),
                ErrorPhase::Compile => self.fail(
                    responder,
                    rec,
                    500,
                    WireError::internal(),
                    false,
                    ExtraHeaders::none(),
                ),
            },
            Err(JobError::Panic) | Err(JobError::Internal) => self.fail(
                responder,
                rec,
                500,
                WireError::internal(),
                false,
                ExtraHeaders::none(),
            ),
        }
    }

    async fn handle_evaluate_rule(
        &self,
        req: Request<Incoming>,
        responder: Responder,
        rec: &mut ReqRecord,
        name: &str,
        query: Option<&str>,
    ) -> Response<FullBody> {
        let has_body = request_has_body(&req);
        let version = match parse_version_query(query) {
            Ok(v) => v,
            Err(err) => return self.fail(responder, rec, 400, err, has_body, ExtraHeaders::none()),
        };
        let (body, hold) = match read_request_body(
            req,
            self.config.max_body,
            self.config.request_timeout,
            &self.budget,
        )
        .await
        {
            Ok(result) => result,
            Err((status, err)) => return self.fail_body(responder, rec, status, err),
        };
        let acquired = match self.store.acquire(name, version) {
            Some(acquired) => acquired,
            None => {
                return self.fail(
                    responder,
                    rec,
                    404,
                    WireError::new("not_found", "rule not found"),
                    false,
                    ExtraHeaders::none(),
                );
            }
        };
        let ver = acquired.version();
        let metrics = acquired.metrics();
        rec.metric_rule = Some(metrics.clone());
        rec.version = Some(ver);
        let source = match acquired {
            Acquired::Compiled { rule, .. } => EvalSource::Compiled(rule),
            Acquired::Lazy { expression, .. } => EvalSource::Lazy {
                name: name.to_string(),
                version: ver,
                expression,
            },
        };
        let limits = Limits {
            time: self.config.eval_timeout,
            memory: self.config.eval_memory,
        };
        let handle = match self.pool.submit_evaluate(
            source,
            body,
            None,
            limits,
            Some(metrics),
            Some(name.to_string()),
            hold.clone(),
        ) {
            Ok(handle) => handle,
            Err(QueueFull) => {
                return self.fail(
                    responder,
                    rec,
                    503,
                    WireError::new("queue_full", "evaluation queue is full"),
                    false,
                    ExtraHeaders::retry_after("1"),
                );
            }
        };
        let reply = handle.wait().await;
        drop(hold);
        rec.queue_wait = rec.queue_wait.saturating_add(reply.queue_wait);
        self.finish_eval(reply.result, responder, rec)
    }

    async fn handle_debug(
        self: &Arc<Self>,
        req: Request<Incoming>,
        responder: Responder,
        rec: &mut ReqRecord,
    ) -> Response<FullBody> {
        let (body, hold) = match read_request_body(
            req,
            self.config.max_body,
            self.config.request_timeout,
            &self.budget,
        )
        .await
        {
            Ok(result) => result,
            Err((status, err)) => return self.fail_body(responder, rec, status, err),
        };
        let request = match parse_debug_body(&body, self.config.max_expression) {
            Ok(request) => request,
            Err(err) => return self.fail(responder, rec, 400, err, false, ExtraHeaders::none()),
        };
        drop(body);
        let expression = Arc::<[u8]>::from(request.expression);
        let compiled = match self
            .compile_on_worker(expression, None, hold.clone(), responder, rec)
            .await
        {
            Ok(compiled) => compiled,
            Err(response) => return response,
        };
        let limits = Limits {
            time: self.config.eval_timeout,
            memory: self.config.eval_memory,
        };
        let handle = match self.pool.submit_evaluate(
            EvalSource::Compiled(compiled),
            request.input,
            request.bindings,
            limits,
            None,
            None,
            hold.clone(),
        ) {
            Ok(handle) => handle,
            Err(QueueFull) => {
                return self.fail(
                    responder,
                    rec,
                    503,
                    WireError::new("queue_full", "evaluation queue is full"),
                    false,
                    ExtraHeaders::retry_after("1"),
                );
            }
        };
        let reply = handle.wait().await;
        drop(hold);
        rec.queue_wait = rec.queue_wait.saturating_add(reply.queue_wait);
        self.finish_eval(reply.result, responder, rec)
    }
}
