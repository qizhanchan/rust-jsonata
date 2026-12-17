#![forbid(unsafe_code)]
//! JSONata HTTP rule service (`jsonatad`).
//!
//! The server is generic over [`Engine`], so the HTTP, storage, worker-pool,
//! metrics, and shutdown logic are tested with a fake engine; the binary uses
//! the real `jsonata` evaluator through [`JsonataEngine`].

mod auth;
mod body;
mod budget;
mod cache;
mod config;
mod engine;
mod engine_jsonata;
mod fsutil;
mod handlers;
mod logger;
mod metrics;
mod names;
mod pool;
mod respond;
mod server;
mod store;
mod wire;

pub use config::{Config, Profile, parse_duration, parse_size};
pub use engine::{Engine, EngineError, ErrorPhase, Limits};
pub use engine_jsonata::{JsonataEngine, connect as connect_engine};
pub use logger::{LogValue, Logger};
pub use server::{Server, ServerError};
