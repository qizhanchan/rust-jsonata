//! Echo-engine server used for local load testing.
//!
//! This example wires the service to a fake engine that echoes the raw input
//! JSON bytes, so the HTTP and worker stack can be benchmarked before the real
//! JSONata engine is available.

use std::process::ExitCode;
use std::sync::Arc;

use jsonatad::{Config, Engine, EngineError, Limits, Logger, Server};

struct EchoEngine;

struct EchoRule;

impl Engine for EchoEngine {
    type Rule = EchoRule;
    type Session = Vec<u8>;

    fn compile(&self, expression: &[u8]) -> Result<Arc<Self::Rule>, EngineError> {
        if expression == b"compile_error" {
            return Err(EngineError::compile(
                "S0207",
                "Unexpected end of expression",
                Some(0),
                None,
            ));
        }
        Ok(Arc::new(EchoRule))
    }

    fn new_session(&self) -> Self::Session {
        Vec::new()
    }

    fn evaluate<'a>(
        &self,
        session: &'a mut Self::Session,
        _rule: &Self::Rule,
        input: &[u8],
        _bindings: Option<&[u8]>,
        _limits: Limits,
    ) -> Result<Option<&'a [u8]>, EngineError> {
        if input.is_empty() {
            Ok(None)
        } else {
            session.clear();
            session.extend_from_slice(input);
            Ok(Some(&session[..]))
        }
    }
}

#[tokio::main]
async fn main() -> ExitCode {
    let logger = Logger::new();
    let result = run(logger.clone()).await;
    logger.flush(std::time::Duration::from_millis(100));
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            logger.error("fatal", &[("error", jsonatad::LogValue::Str(&message))]);
            logger.flush(std::time::Duration::from_millis(100));
            ExitCode::from(1)
        }
    }
}

async fn run(logger: Logger) -> Result<(), String> {
    let config = Config::parse_args(std::env::args_os(), std::env::var("JSONATAD_TOKEN").ok())?;
    let server = Server::bind(Arc::new(EchoEngine), config, logger).await;
    let server = match server {
        Ok(server) => server,
        Err(e) => return Err(e.to_string()),
    };
    let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        .map_err(|e| format!("cannot install SIGTERM handler: {e}"))?;
    let mut int = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::interrupt())
        .map_err(|e| format!("cannot install SIGINT handler: {e}"))?;
    tokio::select! {
        _ = term.recv() => {}
        _ = int.recv() => {}
    }
    server.shutdown().await;
    Ok(())
}
