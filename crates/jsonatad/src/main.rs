#![forbid(unsafe_code)]
//! Binary for the JSONata HTTP rule service.

use std::process::ExitCode;
use std::sync::Arc;

use jsonatad::{Config, LogValue, Logger, Server};

fn main() -> ExitCode {
    let logger = Logger::new();
    match run(&logger) {
        Ok(()) => {
            logger.flush(std::time::Duration::from_millis(100));
            ExitCode::SUCCESS
        }
        Err(message) => {
            logger.error("fatal", &[("error", LogValue::Str(&message))]);
            logger.flush(std::time::Duration::from_millis(100));
            ExitCode::from(1)
        }
    }
}

#[tokio::main]
async fn run(logger: &Logger) -> Result<(), String> {
    let config = Config::parse_args(std::env::args_os(), std::env::var("JSONATAD_TOKEN").ok())?;
    let engine = jsonatad::connect_engine(&config)?;
    logger.info(
        "listening",
        &[
            ("addr", LogValue::Str(&config.addr)),
            ("workers", LogValue::UInt(config.workers as u64)),
            ("queue", LogValue::UInt(config.queue as u64)),
            ("keep_versions", LogValue::UInt(config.keep_versions as u64)),
            ("max_body", LogValue::UInt(config.max_body as u64)),
            (
                "max_expression",
                LogValue::UInt(config.max_expression as u64),
            ),
            (
                "eval_timeout_ms",
                LogValue::UInt(u64::try_from(config.eval_timeout.as_millis()).unwrap_or(u64::MAX)),
            ),
            ("eval_memory", LogValue::UInt(config.eval_memory as u64)),
            (
                "session_retain",
                LogValue::UInt(config.session_retain as u64),
            ),
            (
                "profile",
                LogValue::Str(match config.profile {
                    jsonatad::Profile::Standard => "standard",
                    jsonatad::Profile::Decimal => "decimal",
                }),
            ),
            ("auth_enabled", LogValue::Bool(config.token_is_enabled())),
        ],
    );
    let server = Server::bind(Arc::new(engine), config, logger.clone())
        .await
        .map_err(|e| e.to_string())?;

    let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        .map_err(|e| format!("cannot install SIGTERM handler: {e}"))?;
    let mut int = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::interrupt())
        .map_err(|e| format!("cannot install SIGINT handler: {e}"))?;
    tokio::select! {
        _ = term.recv() => {}
        _ = int.recv() => {}
    }
    logger.info("shutting down", &[]);
    server.shutdown().await;
    logger.info("stopped", &[]);
    Ok(())
}
