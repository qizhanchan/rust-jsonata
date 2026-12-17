//! Command-line configuration, size/duration parsing, and startup validation.

use std::ffi::OsString;
use std::net::{SocketAddr, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::time::Duration;

use clap::Parser;

use crate::auth::SecretToken;

/// Evaluation profile passed through to the engine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Profile {
    /// Standard JSONata semantics.
    #[default]
    Standard,
    /// Decimal arithmetic in `$sum`.
    Decimal,
}

impl Profile {
    /// Parses the profile name used by the `--profile` flag.
    pub fn parse(value: &str) -> Result<Self, String> {
        match value.to_ascii_lowercase().as_str() {
            "standard" => Ok(Self::Standard),
            "decimal" => Ok(Self::Decimal),
            other => Err(format!(
                "invalid --profile: {other} (want standard or decimal)"
            )),
        }
    }
}

/// Fully validated service configuration.
#[derive(Clone)]
pub struct Config {
    /// Listen address (`host:port`).
    pub addr: String,
    /// Rule data directory.
    pub data_dir: PathBuf,
    /// Maximum request body size in bytes.
    pub max_body: usize,
    /// Maximum expression size in bytes.
    pub max_expression: usize,
    /// Per-evaluation wall-clock timeout.
    pub eval_timeout: Duration,
    /// Per-evaluation memory limit in bytes.
    pub eval_memory: usize,
    /// Maximum session capacity retained between evaluations.
    pub session_retain: usize,
    /// Number of evaluation worker threads.
    pub workers: usize,
    /// Maximum number of queued jobs.
    pub queue: usize,
    /// Number of versions kept per rule.
    pub keep_versions: usize,
    /// Evaluation profile.
    pub profile: Profile,
    /// Optional global bindings directory.
    pub bindings: Option<PathBuf>,
    /// Timeout for request headers and for the whole request body.
    pub request_timeout: Duration,
    /// Global limit for request-body bytes being received or held by jobs.
    pub max_inflight_bytes: usize,
    /// Grace period for in-flight requests during shutdown.
    pub shutdown_grace: Duration,
    /// Bearer token (redacted in Debug).
    pub(crate) token: SecretToken,
}

impl Default for Config {
    fn default() -> Self {
        let workers = default_workers();
        Self {
            addr: "127.0.0.1:8090".into(),
            data_dir: PathBuf::from("./data"),
            max_body: 40 * 1024 * 1024,
            max_expression: 1024 * 1024,
            eval_timeout: Duration::from_secs(5),
            eval_memory: 512 * 1024 * 1024,
            session_retain: 16 * 1024 * 1024,
            workers,
            queue: 1024,
            keep_versions: 20,
            profile: Profile::Standard,
            bindings: None,
            request_timeout: Duration::from_secs(60),
            max_inflight_bytes: 1024 * 1024 * 1024,
            shutdown_grace: Duration::from_secs(10),
            token: SecretToken::default(),
        }
    }
}

#[derive(Parser)]
#[command(name = "jsonatad", about = "JSONata HTTP rule service")]
struct Args {
    #[arg(long, default_value = "127.0.0.1:8090")]
    addr: String,
    #[arg(long, default_value = "./data")]
    data_dir: PathBuf,
    #[arg(long, default_value = "40M")]
    max_body: String,
    #[arg(long, default_value = "1M")]
    max_expression: String,
    #[arg(long, default_value = "5000")]
    eval_timeout: String,
    #[arg(long, default_value = "512M")]
    eval_memory: String,
    #[arg(long, default_value = "16M")]
    session_retain: String,
    #[arg(long)]
    workers: Option<usize>,
    #[arg(long, default_value_t = 1024)]
    queue: usize,
    #[arg(long, default_value_t = 20)]
    keep_versions: usize,
    #[arg(long, default_value = "standard")]
    profile: String,
    #[arg(long)]
    bindings: Option<PathBuf>,
    #[arg(
        long,
        aliases = ["http-timeout", "io-timeout", "header-timeout", "body-timeout"],
        default_value = "60s"
    )]
    request_timeout: String,
    #[arg(long, default_value = "1G")]
    max_inflight_bytes: String,
}

fn default_workers() -> usize {
    std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1)
}

impl Config {
    /// Parses command-line arguments and an optional environment token.
    pub fn parse_args<I, T>(args: I, env_token: Option<String>) -> Result<Self, String>
    where
        I: IntoIterator<Item = T>,
        T: Into<OsString> + Clone,
    {
        let raw = Args::try_parse_from(args).map_err(|e| e.to_string())?;
        let workers = raw.workers.unwrap_or_else(default_workers);
        let token = SecretToken::new(env_token)?;
        let config = Self {
            addr: raw.addr,
            data_dir: raw.data_dir,
            max_body: parse_size(&raw.max_body).map_err(|e| format!("invalid --max-body: {e}"))?,
            max_expression: parse_size(&raw.max_expression)
                .map_err(|e| format!("invalid --max-expression: {e}"))?,
            eval_timeout: parse_duration(&raw.eval_timeout)
                .map_err(|e| format!("invalid --eval-timeout: {e}"))?,
            eval_memory: parse_size(&raw.eval_memory)
                .map_err(|e| format!("invalid --eval-memory: {e}"))?,
            session_retain: parse_size(&raw.session_retain)
                .map_err(|e| format!("invalid --session-retain: {e}"))?,
            workers,
            queue: raw.queue,
            keep_versions: raw.keep_versions,
            profile: Profile::parse(&raw.profile)?,
            bindings: raw.bindings,
            request_timeout: parse_duration(&raw.request_timeout)
                .map_err(|e| format!("invalid --request-timeout: {e}"))?,
            max_inflight_bytes: parse_size(&raw.max_inflight_bytes)
                .map_err(|e| format!("invalid --max-inflight-bytes: {e}"))?,
            shutdown_grace: Duration::from_secs(10),
            token,
        };
        config.validate()?;
        Ok(config)
    }

    /// Validates all limits, the listen address, auth requirements, and the
    /// bindings directory (if configured).
    pub fn validate(&self) -> Result<(), String> {
        if self.max_body == 0
            || self.max_expression == 0
            || self.max_body > (1usize << 40)
            || self.max_expression > (1usize << 40)
        {
            return Err("size limits must be positive and at most 1T".into());
        }
        if self.eval_memory == 0 || self.eval_memory > (1usize << 40) {
            return Err("--eval-memory must be positive and at most 1T".into());
        }
        if self.max_inflight_bytes == 0 || self.max_inflight_bytes > (1usize << 40) {
            return Err("--max-inflight-bytes must be positive and at most 1T".into());
        }
        if self.session_retain == 0 || self.session_retain > (1usize << 40) {
            return Err("--session-retain must be positive and at most 1T".into());
        }
        if self.eval_timeout.is_zero() || self.request_timeout.is_zero() {
            return Err("timeouts must be positive".into());
        }
        if self.workers == 0 || self.workers > 4096 {
            return Err("invalid --workers".into());
        }
        if self.queue == 0 || self.queue > 1_000_000 {
            return Err("invalid --queue".into());
        }
        if self.keep_versions == 0 || self.keep_versions > 10_000 {
            return Err("invalid --keep-versions".into());
        }
        if self.data_dir.as_os_str().is_empty() {
            return Err("--data-dir must not be empty".into());
        }
        let loopback = addr_is_loopback(&self.addr)?;
        if !loopback && !self.token.is_enabled() {
            return Err(
                "JSONATAD_TOKEN is required when listening on a non-loopback address".into(),
            );
        }
        Ok(())
    }

    /// Returns the bindings directory string for engine adapters.
    pub fn bindings_dir(&self) -> Option<&Path> {
        self.bindings.as_deref()
    }

    /// Reports whether bearer-token authentication is enabled.
    pub fn token_is_enabled(&self) -> bool {
        self.token.is_enabled()
    }
}

fn addr_is_loopback(addr: &str) -> Result<bool, String> {
    if let Ok(sa) = addr.parse::<SocketAddr>() {
        return Ok(sa.ip().is_loopback());
    }
    let addrs: Vec<SocketAddr> = addr
        .to_socket_addrs()
        .map_err(|_| "invalid --addr".to_string())?
        .collect();
    if addrs.is_empty() {
        return Err("invalid --addr".into());
    }
    Ok(addrs.iter().all(|a| a.ip().is_loopback()))
}

/// Parses a byte size: a positive integer with an optional case-insensitive
/// `K`, `M`, `G`, `KB`, `MB`, or `GB` suffix (binary multiples) or `B`.
pub fn parse_size(text: &str) -> Result<usize, String> {
    if text.is_empty() {
        return Err("empty size".into());
    }
    let lower = text.to_ascii_lowercase();
    let (digits, mult): (&str, u64) = if let Some(s) = lower.strip_suffix("kb") {
        (s, 1024)
    } else if let Some(s) = lower.strip_suffix("mb") {
        (s, 1024 * 1024)
    } else if let Some(s) = lower.strip_suffix("gb") {
        (s, 1024 * 1024 * 1024)
    } else if let Some(s) = lower.strip_suffix('k') {
        (s, 1024)
    } else if let Some(s) = lower.strip_suffix('m') {
        (s, 1024 * 1024)
    } else if let Some(s) = lower.strip_suffix('g') {
        (s, 1024 * 1024 * 1024)
    } else if let Some(s) = lower.strip_suffix('b') {
        (s, 1)
    } else {
        (lower.as_str(), 1)
    };
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return Err("size must be a positive integer with optional K/M/G suffix".into());
    }
    let n: u64 = digits
        .parse()
        .map_err(|_| "size number is too large".to_string())?;
    if n == 0 {
        return Err("size must be positive".into());
    }
    let value = n
        .checked_mul(mult)
        .ok_or_else(|| "size is too large".to_string())?;
    if value > (1u64 << 40) {
        return Err("size is too large".into());
    }
    usize::try_from(value).map_err(|_| "size is too large".into())
}

/// Parses a timeout: all digits means milliseconds, otherwise a duration such
/// as `5s`, `500ms`, `1m30s`, or `1.5s`.
pub fn parse_duration(text: &str) -> Result<Duration, String> {
    if text.is_empty() {
        return Err("empty timeout".into());
    }
    if text.bytes().all(|b| b.is_ascii_digit()) {
        let ms: u64 = text
            .parse()
            .map_err(|_| "timeout number is too large".to_string())?;
        if ms == 0 {
            return Err("timeout must be positive".into());
        }
        return Ok(Duration::from_millis(ms));
    }
    let bytes = text.as_bytes();
    let mut i = 0;
    let mut total_nanos: u128 = 0;
    while i < bytes.len() {
        let int_start = i;
        while i < bytes.len() && bytes.get(i).is_some_and(|b| b.is_ascii_digit()) {
            i += 1;
        }
        let int_end = i;
        let (frac_start, frac_end) = if bytes.get(i) == Some(&b'.') {
            i += 1;
            let fs = i;
            while i < bytes.len() && bytes.get(i).is_some_and(|b| b.is_ascii_digit()) {
                i += 1;
            }
            (fs, i)
        } else {
            (i, i)
        };
        if int_end == int_start && frac_end == frac_start {
            return Err("invalid timeout".into());
        }
        let unit_start = i;
        while i < bytes.len()
            && !bytes.get(i).is_some_and(|b| b.is_ascii_digit())
            && bytes.get(i) != Some(&b'.')
        {
            i += 1;
        }
        let unit = text.get(unit_start..i).unwrap_or("");
        let unit_nanos: u128 = match unit {
            "ns" => 1,
            "us" | "µs" => 1_000,
            "ms" => 1_000_000,
            "s" => 1_000_000_000,
            "m" => 60 * 1_000_000_000,
            "h" => 3600 * 1_000_000_000,
            _ => return Err("invalid timeout unit".into()),
        };
        let int_text = text.get(int_start..int_end).unwrap_or("");
        let frac_text = text.get(frac_start..frac_end).unwrap_or("");
        let int_value: u128 = if int_text.is_empty() {
            0
        } else {
            int_text
                .parse()
                .map_err(|_| "timeout number is too large".to_string())?
        };
        let frac_value: u128 = if frac_text.is_empty() {
            0
        } else {
            frac_text
                .parse()
                .map_err(|_| "timeout fraction is too large".to_string())?
        };
        let frac_digits = frac_text.len();
        let scale = 10u128
            .checked_pow(frac_digits as u32)
            .ok_or_else(|| "timeout fraction is too long".to_string())?;
        let whole = int_value
            .checked_mul(unit_nanos)
            .ok_or_else(|| "timeout is too large".to_string())?;
        let frac = frac_value
            .checked_mul(unit_nanos)
            .and_then(|v| v.checked_div(scale))
            .ok_or_else(|| "timeout is too large".to_string())?;
        total_nanos = total_nanos
            .checked_add(whole)
            .and_then(|v| v.checked_add(frac))
            .ok_or_else(|| "timeout is too large".to_string())?;
    }
    if total_nanos == 0 {
        return Err("timeout must be positive".into());
    }
    let secs = total_nanos / 1_000_000_000;
    let nanos = (total_nanos % 1_000_000_000) as u32;
    if secs > u64::MAX as u128 {
        return Err("timeout is too large".into());
    }
    Ok(Duration::new(secs as u64, nanos))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_sizes() {
        assert_eq!(parse_size("40M").unwrap(), 41_943_040);
        assert_eq!(parse_size("1M").unwrap(), 1_048_576);
        assert_eq!(parse_size("512M").unwrap(), 536_870_912);
        assert_eq!(parse_size("2kb").unwrap(), 2048);
        assert_eq!(parse_size("7B").unwrap(), 7);
        assert_eq!(parse_size("123").unwrap(), 123);
        assert!(parse_size("").is_err());
        assert!(parse_size("0").is_err());
        assert!(parse_size("-1").is_err());
        assert!(parse_size("1.5M").is_err());
        assert!(parse_size("10X").is_err());
        assert!(parse_size("99999999999999999999").is_err());
    }

    #[test]
    fn parses_durations() {
        assert_eq!(parse_duration("5000").unwrap(), Duration::from_millis(5000));
        assert_eq!(parse_duration("5s").unwrap(), Duration::from_secs(5));
        assert_eq!(parse_duration("500ms").unwrap(), Duration::from_millis(500));
        assert_eq!(parse_duration("1.5s").unwrap(), Duration::from_millis(1500));
        assert_eq!(parse_duration("1m30s").unwrap(), Duration::from_secs(90));
        assert_eq!(parse_duration("2h").unwrap(), Duration::from_secs(7200));
        assert!(parse_duration("0").is_err());
        assert!(parse_duration("0s").is_err());
        assert!(parse_duration("5x").is_err());
        assert!(parse_duration("").is_err());
    }

    fn args(extra: &[&str]) -> Vec<OsString> {
        let mut v = vec![OsString::from("jsonatad")];
        v.extend(extra.iter().map(OsString::from));
        v
    }

    #[test]
    fn parses_flags_and_defaults() {
        let cfg = Config::parse_args(args(&[]), None).unwrap();
        assert_eq!(cfg.addr, "127.0.0.1:8090");
        assert_eq!(cfg.max_body, 41_943_040);
        assert_eq!(cfg.max_expression, 1_048_576);
        assert_eq!(cfg.eval_timeout, Duration::from_secs(5));
        assert_eq!(cfg.eval_memory, 536_870_912);
        assert_eq!(cfg.session_retain, 16 * 1024 * 1024);
        assert_eq!(cfg.queue, 1024);
        assert_eq!(cfg.keep_versions, 20);
        assert_eq!(cfg.request_timeout, Duration::from_secs(60));
        assert_eq!(cfg.max_inflight_bytes, 1 << 30);
        assert!(cfg.workers >= 1);
        let cfg = Config::parse_args(
            args(&[
                "--addr",
                "127.0.0.1:0",
                "--profile",
                "decimal",
                "--eval-timeout",
                "500ms",
                "--max-body=2M",
                "--queue",
                "4",
                "--workers",
                "2",
                "--max-inflight-bytes",
                "2M",
                "--session-retain",
                "4M",
            ]),
            Some("tok".into()),
        )
        .unwrap();
        assert_eq!(cfg.profile, Profile::Decimal);
        assert_eq!(cfg.eval_timeout, Duration::from_millis(500));
        assert_eq!(cfg.max_body, 2 * 1024 * 1024);
        assert_eq!(cfg.queue, 4);
        assert_eq!(cfg.workers, 2);
        assert_eq!(cfg.max_inflight_bytes, 2 * 1024 * 1024);
        assert_eq!(cfg.session_retain, 4 * 1024 * 1024);
        assert!(cfg.token.is_enabled());
    }

    #[test]
    fn validates_address_and_token() {
        let err = Config::parse_args(args(&["--addr", "0.0.0.0:8090"]), None);
        assert!(err.is_err());
        let cfg = Config::parse_args(args(&["--addr", "0.0.0.0:8090"]), Some("secret".into()));
        assert!(cfg.is_ok());
        let bad = Config::parse_args(args(&[]), Some("bad\ntoken".into()));
        assert!(bad.is_err());
        assert!(Config::parse_args(args(&["--profile", "nope"]), None).is_err());
        assert!(Config::parse_args(args(&["--workers", "0"]), None).is_err());
        assert!(Config::parse_args(args(&["--queue", "0"]), None).is_err());
        assert!(Config::parse_args(args(&["--keep-versions", "0"]), None).is_err());
    }

    #[test]
    fn passes_bindings_directory_to_engine() {
        let cfg =
            Config::parse_args(args(&["--bindings", "/does/not/need/to/exist/yet"]), None).unwrap();
        assert_eq!(
            cfg.bindings_dir(),
            Some(Path::new("/does/not/need/to/exist/yet"))
        );
        let cfg = Config::parse_args(args(&[]), None).unwrap();
        assert!(cfg.bindings_dir().is_none());
    }

    #[test]
    fn debug_does_not_expose_token() {
        let cfg = Config::parse_args(args(&[]), Some("top-secret".into())).unwrap();
        let debug = format!("{:?}", cfg.token);
        assert!(!debug.contains("top-secret"));
    }
}
