//! Minimal JSON-lines logger on stderr with a bounded non-blocking queue,
//! batched writes, and visible drop accounting.

use std::fmt::Write as _;
use std::io::Write as _;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, TrySendError, sync_channel};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// One structured log field value.
pub enum LogValue<'a> {
    /// String value.
    Str(&'a str),
    /// Unsigned integer value.
    UInt(u64),
    /// Signed integer value.
    Int(i64),
    /// Boolean value.
    Bool(bool),
}

/// Cloneable handle to the background JSON-lines log writer.
#[derive(Clone)]
pub struct Logger {
    sender: Option<SyncSender<String>>,
    pending: Arc<AtomicUsize>,
    dropped_total: Arc<AtomicU64>,
    dropped_unreported: Arc<AtomicU64>,
}

impl Default for Logger {
    fn default() -> Self {
        Self::new()
    }
}

impl Logger {
    /// Creates a logger writing JSON lines to stderr.
    pub fn new() -> Self {
        let (tx, rx) = sync_channel::<String>(16384);
        let pending = Arc::new(AtomicUsize::new(0));
        let dropped_total = Arc::new(AtomicU64::new(0));
        let dropped_unreported = Arc::new(AtomicU64::new(0));
        let pending_writer = pending.clone();
        let dropped_writer = dropped_unreported.clone();
        let spawned = std::thread::Builder::new()
            .name("jsonatad-log".into())
            .spawn(move || {
                let stderr = std::io::stderr();
                writer_loop(rx, pending_writer, dropped_writer, |batch| {
                    let mut out = stderr.lock();
                    let _ = out.write_all(batch.as_bytes());
                    let _ = out.flush();
                });
            });
        if spawned.is_err() {
            return Self {
                sender: None,
                pending,
                dropped_total,
                dropped_unreported,
            };
        }
        Self {
            sender: Some(tx),
            pending,
            dropped_total,
            dropped_unreported,
        }
    }

    /// Creates a logger that writes to a custom sink (for tests).
    #[cfg(test)]
    pub(crate) fn with_sink<F>(capacity: usize, mut sink: F) -> (Self, Arc<AtomicUsize>)
    where
        F: FnMut(&str) + Send + 'static,
    {
        let (tx, rx) = sync_channel::<String>(capacity);
        let pending = Arc::new(AtomicUsize::new(0));
        let dropped_total = Arc::new(AtomicU64::new(0));
        let dropped_unreported = Arc::new(AtomicU64::new(0));
        let pending_writer = pending.clone();
        let dropped_writer = dropped_unreported.clone();
        let _ = std::thread::Builder::new()
            .name("jsonatad-log-test".into())
            .spawn(move || {
                writer_loop(rx, pending_writer, dropped_writer, move |batch| {
                    sink(batch);
                });
            });
        (
            Self {
                sender: Some(tx),
                pending: pending.clone(),
                dropped_total,
                dropped_unreported,
            },
            pending,
        )
    }

    /// Logs one informational line.
    pub fn info(&self, msg: &str, fields: &[(&str, LogValue<'_>)]) {
        self.log("info", msg, fields);
    }

    /// Logs one warning line.
    pub fn warn(&self, msg: &str, fields: &[(&str, LogValue<'_>)]) {
        self.log("warn", msg, fields);
    }

    /// Logs one error line.
    pub fn error(&self, msg: &str, fields: &[(&str, LogValue<'_>)]) {
        self.log("error", msg, fields);
    }

    /// Writes one JSON object line.
    pub fn log(&self, level: &str, msg: &str, fields: &[(&str, LogValue<'_>)]) {
        let Some(sender) = &self.sender else {
            return;
        };
        let line = format_line(level, msg, fields);
        self.pending.fetch_add(1, Ordering::Relaxed);
        match sender.try_send(line) {
            Ok(()) => {}
            Err(TrySendError::Full(_)) => {
                self.pending.fetch_sub(1, Ordering::Relaxed);
                self.dropped_total.fetch_add(1, Ordering::Relaxed);
                self.dropped_unreported.fetch_add(1, Ordering::Relaxed);
            }
            Err(TrySendError::Disconnected(_)) => {
                self.pending.fetch_sub(1, Ordering::Relaxed);
            }
        }
    }

    /// Returns the total number of lines dropped because the queue was full.
    pub fn dropped_total(&self) -> u64 {
        self.dropped_total.load(Ordering::Relaxed)
    }

    /// Waits briefly for queued lines to be written.
    pub fn flush(&self, timeout: Duration) {
        let deadline = Instant::now() + timeout;
        while self.pending.load(Ordering::Relaxed) > 0 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

fn writer_loop<F>(
    rx: Receiver<String>,
    pending: Arc<AtomicUsize>,
    dropped_unreported: Arc<AtomicU64>,
    mut sink: F,
) where
    F: FnMut(&str),
{
    while let Ok(first) = rx.recv() {
        let mut batch = first;
        let mut count = 1usize;
        while let Ok(line) = rx.try_recv() {
            batch.push_str(&line);
            count = count.saturating_add(1);
        }
        let dropped = dropped_unreported.swap(0, Ordering::Relaxed);
        if dropped > 0 {
            batch.push_str(&format_line(
                "warn",
                "log lines dropped",
                &[("dropped", LogValue::UInt(dropped))],
            ));
        }
        sink(&batch);
        pending.fetch_sub(count, Ordering::Relaxed);
    }
}

fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = mp + if mp < 10 { 3 } else { -9 };
    (y + if m <= 2 { 1 } else { 0 }, m as u32, d as u32)
}

fn timestamp() -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or(Duration::ZERO);
    let secs = now.as_secs();
    let millis = now.subsec_millis();
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let (y, m, d) = civil_from_days(days);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{millis:03}Z",
        rem / 3600,
        (rem % 3600) / 60,
        rem % 60
    )
}

fn push_json_str(out: &mut String, s: &str) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

fn format_line(level: &str, msg: &str, fields: &[(&str, LogValue<'_>)]) -> String {
    let mut out = String::with_capacity(192);
    out.push_str("{\"time\":");
    push_json_str(&mut out, &timestamp());
    out.push_str(",\"level\":");
    push_json_str(&mut out, level);
    out.push_str(",\"msg\":");
    push_json_str(&mut out, msg);
    for (key, value) in fields {
        out.push(',');
        push_json_str(&mut out, key);
        out.push(':');
        match value {
            LogValue::Str(s) => push_json_str(&mut out, s),
            LogValue::UInt(n) => {
                let _ = write!(out, "{n}");
            }
            LogValue::Int(n) => {
                let _ = write!(out, "{n}");
            }
            LogValue::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        }
    }
    out.push_str("}\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Condvar, Mutex};
    use std::time::Duration;

    #[test]
    fn line_is_valid_json_with_escaped_fields() {
        let line = format_line(
            "info",
            "request",
            &[
                ("rule", LogValue::Str("Order")),
                ("status", LogValue::UInt(200)),
                ("msg2", LogValue::Str("a\"b\n")),
                ("ok", LogValue::Bool(true)),
            ],
        );
        assert!(line.ends_with('\n'));
        let parsed: serde_json::Value = serde_json::from_str(line.trim_end()).unwrap();
        assert_eq!(parsed["msg"], "request");
        assert_eq!(parsed["rule"], "Order");
        assert_eq!(parsed["status"], 200);
        assert_eq!(parsed["msg2"], "a\"b\n");
        assert_eq!(parsed["ok"], true);
    }

    #[test]
    fn sink_receives_lines_and_flushes() {
        let (tx, rx) = sync_channel::<String>(8);
        let (logger, pending) = Logger::with_sink(16, move |batch| {
            for line in batch.lines() {
                let _ = tx.send(line.to_string());
            }
        });
        logger.info("hello", &[("n", LogValue::UInt(7))]);
        logger.flush(Duration::from_secs(2));
        assert_eq!(pending.load(Ordering::Relaxed), 0);
        let line = rx.recv_timeout(Duration::from_secs(2)).unwrap();
        let parsed: serde_json::Value = serde_json::from_str(&line).unwrap();
        assert_eq!(parsed["msg"], "hello");
        assert_eq!(parsed["n"], 7);
    }

    #[test]
    fn dropped_lines_are_counted_and_reported_when_room_returns() {
        let gate = Arc::new((Mutex::new(false), Condvar::new()));
        let entered = Arc::new((Mutex::new(false), Condvar::new()));
        let batches = Arc::new(Mutex::new(Vec::<String>::new()));
        let gate_sink = gate.clone();
        let entered_sink = entered.clone();
        let batches_sink = batches.clone();
        let (logger, _pending) = Logger::with_sink(1, move |batch| {
            {
                let mut e = entered_sink.0.lock().unwrap();
                *e = true;
                entered_sink.1.notify_all();
            }
            let mut g = gate_sink.0.lock().unwrap();
            while !*g {
                g = gate_sink.1.wait(g).unwrap();
            }
            batches_sink.lock().unwrap().push(batch.to_string());
        });
        logger.info("first", &[]);
        {
            let mut e = entered.0.lock().unwrap();
            while !*e {
                e = entered.1.wait(e).unwrap();
            }
        }
        // The writer is blocked in the sink; capacity is 1, so most of these
        // are dropped while one may remain queued.
        for i in 0..10 {
            logger.info("burst", &[("i", LogValue::UInt(i))]);
        }
        assert!(logger.dropped_total() >= 8);
        {
            let mut g = gate.0.lock().unwrap();
            *g = true;
            gate.1.notify_all();
        }
        logger.flush(Duration::from_secs(2));
        let combined: String = batches.lock().unwrap().join("");
        let mut saw_summary = false;
        let mut reported = 0u64;
        for line in combined.lines() {
            let parsed: serde_json::Value = serde_json::from_str(line).unwrap();
            if parsed["msg"] == "log lines dropped" {
                saw_summary = true;
                reported += parsed["dropped"].as_u64().unwrap();
            }
        }
        assert!(saw_summary, "missing dropped summary in {combined}");
        assert_eq!(reported, logger.dropped_total());
    }
}
