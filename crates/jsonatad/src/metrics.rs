//! Lock-free Prometheus metrics for requests, evaluations, and queue depth.

use std::fmt::Write as _;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::time::Duration;

/// Bucket upper bounds in nanoseconds (seconds: .001 .005 .01 .025 .05 .1
/// .25 .5 1 2.5 5 10, then +Inf).
const BUCKET_NS: [u64; 12] = [
    1_000_000,
    5_000_000,
    10_000_000,
    25_000_000,
    50_000_000,
    100_000_000,
    250_000_000,
    500_000_000,
    1_000_000_000,
    2_500_000_000,
    5_000_000_000,
    10_000_000_000,
];

const BUCKET_LE: [&str; 12] = [
    "0.001", "0.005", "0.01", "0.025", "0.05", "0.1", "0.25", "0.5", "1", "2.5", "5", "10",
];

const BUCKET_COUNT: usize = 13;

fn new_buckets() -> [AtomicU64; BUCKET_COUNT] {
    std::array::from_fn(|_| AtomicU64::new(0))
}

fn bucket_index(ns: u64) -> usize {
    for (i, bound) in BUCKET_NS.iter().enumerate() {
        if ns <= *bound {
            return i;
        }
    }
    BUCKET_NS.len()
}

fn observe(hist: &[AtomicU64; BUCKET_COUNT], sum: &AtomicU64, count: &AtomicU64, dur: Duration) {
    let ns = u64::try_from(dur.as_nanos()).unwrap_or(u64::MAX);
    let b = bucket_index(ns);
    for slot in hist.iter().skip(b) {
        slot.fetch_add(1, Ordering::Relaxed);
    }
    sum.fetch_add(ns, Ordering::Relaxed);
    count.fetch_add(1, Ordering::Relaxed);
}

/// Global request metrics shared by every connection.
pub struct GlobalMetrics {
    status: [AtomicU64; 600],
    hist: [AtomicU64; BUCKET_COUNT],
    sum_ns: AtomicU64,
    count: AtomicU64,
    active: AtomicI64,
}

impl GlobalMetrics {
    /// Creates an empty global registry.
    pub fn new() -> Self {
        Self {
            status: std::array::from_fn(|_| AtomicU64::new(0)),
            hist: new_buckets(),
            sum_ns: AtomicU64::new(0),
            count: AtomicU64::new(0),
            active: AtomicI64::new(0),
        }
    }

    /// Records one completed request.
    pub fn record_request(&self, status: u16, dur: Duration) {
        let idx = usize::from(status);
        if let Some(slot) = self.status.get(idx) {
            slot.fetch_add(1, Ordering::Relaxed);
        }
        observe(&self.hist, &self.sum_ns, &self.count, dur);
    }

    /// Marks one evaluation as active.
    pub fn inc_active(&self) {
        self.active.fetch_add(1, Ordering::Relaxed);
    }

    /// Marks one evaluation as finished.
    pub fn dec_active(&self) {
        let _ = self
            .active
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |v| {
                Some(if v > 0 { v - 1 } else { 0 })
            });
    }
}

impl Default for GlobalMetrics {
    fn default() -> Self {
        Self::new()
    }
}

/// Per-rule request counters, histogram, and active gauge.
///
/// Only rules that currently exist in the store keep a `RuleMetrics`; when a
/// rule is deleted its `Arc` disappears from the table and its series vanish
/// from `/metrics`.
pub struct RuleMetrics {
    status: Box<[AtomicU64]>,
    hist: [AtomicU64; BUCKET_COUNT],
    sum_ns: AtomicU64,
    count: AtomicU64,
    active: AtomicI64,
}

impl RuleMetrics {
    /// Creates fresh zeroed metrics for a rule.
    pub fn new() -> Self {
        let status = (0..600).map(|_| AtomicU64::new(0)).collect();
        Self {
            status,
            hist: new_buckets(),
            sum_ns: AtomicU64::new(0),
            count: AtomicU64::new(0),
            active: AtomicI64::new(0),
        }
    }

    /// Records one request associated with the rule.
    pub fn record_request(&self, status: u16, dur: Duration) {
        if let Some(slot) = self.status.get(usize::from(status)) {
            slot.fetch_add(1, Ordering::Relaxed);
        }
        observe(&self.hist, &self.sum_ns, &self.count, dur);
    }

    /// Marks one evaluation of this rule as active.
    pub fn inc_active(&self) {
        self.active.fetch_add(1, Ordering::Relaxed);
    }

    /// Marks one evaluation of this rule as finished.
    pub fn dec_active(&self) {
        let _ = self
            .active
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |v| {
                Some(if v > 0 { v - 1 } else { 0 })
            });
    }
}

impl Default for RuleMetrics {
    fn default() -> Self {
        Self::new()
    }
}

fn append_metric(out: &mut String, name: &str, labels: &str, val: i64) {
    out.push_str(name);
    if !labels.is_empty() {
        out.push('{');
        out.push_str(labels);
        out.push('}');
    }
    let _ = writeln!(out, " {val}");
}

fn append_metric_u(out: &mut String, name: &str, labels: &str, val: u64) {
    out.push_str(name);
    if !labels.is_empty() {
        out.push('{');
        out.push_str(labels);
        out.push('}');
    }
    let _ = writeln!(out, " {val}");
}

fn append_seconds(out: &mut String, name: &str, labels: &str, ns: u64) {
    out.push_str(name);
    if !labels.is_empty() {
        out.push('{');
        out.push_str(labels);
        out.push('}');
    }
    out.push(' ');
    if ns == 0 {
        out.push('0');
    } else {
        let secs = ns / 1_000_000_000;
        let rem = ns % 1_000_000_000;
        if rem == 0 {
            let _ = write!(out, "{secs}");
        } else {
            let frac = format!("{rem:09}");
            let trimmed = frac.trim_end_matches('0');
            let _ = write!(out, "{secs}.{trimmed}");
        }
    }
    out.push('\n');
}

/// Renders the Prometheus text exposition for this snapshot.
pub fn render(
    global: &GlobalMetrics,
    queue_len: usize,
    inflight_bytes: usize,
    log_dropped: u64,
    rules: &[(String, Arc<RuleMetrics>)],
) -> String {
    let mut out = String::with_capacity(4096);
    out.push_str("# HELP jsonatad_requests_total HTTP requests by status.\n");
    out.push_str("# TYPE jsonatad_requests_total counter\n");
    out.push_str("# HELP jsonatad_rule_requests_total Rule requests by rule and status.\n");
    out.push_str("# TYPE jsonatad_rule_requests_total counter\n");
    out.push_str("# HELP jsonatad_request_duration_seconds Request duration histogram.\n");
    out.push_str("# TYPE jsonatad_request_duration_seconds histogram\n");
    out.push_str(
        "# HELP jsonatad_rule_duration_seconds Rule evaluation/request duration histogram.\n",
    );
    out.push_str("# TYPE jsonatad_rule_duration_seconds histogram\n");
    out.push_str("# HELP jsonatad_active_evaluations Current evaluations.\n");
    out.push_str("# TYPE jsonatad_active_evaluations gauge\n");
    out.push_str("# HELP jsonatad_queue_length Pending evaluation jobs.\n");
    out.push_str("# TYPE jsonatad_queue_length gauge\n");
    out.push_str("# HELP jsonatad_inflight_body_bytes Request body bytes currently in flight.\n");
    out.push_str("# TYPE jsonatad_inflight_body_bytes gauge\n");
    out.push_str(
        "# HELP jsonatad_log_lines_dropped_total Log lines dropped when the queue was full.\n",
    );
    out.push_str("# TYPE jsonatad_log_lines_dropped_total counter\n");

    let mut any_status = false;
    for (idx, slot) in global.status.iter().enumerate() {
        let val = slot.load(Ordering::Relaxed);
        if val > 0 {
            any_status = true;
            let labels = format!("status=\"{idx}\"");
            append_metric_u(&mut out, "jsonatad_requests_total", &labels, val);
        }
    }
    if !any_status {
        out.push_str("jsonatad_requests_total 0\n");
    }
    for (i, le) in BUCKET_LE.iter().enumerate() {
        let labels = format!("le=\"{le}\"");
        let val = global.hist[i].load(Ordering::Relaxed);
        append_metric_u(
            &mut out,
            "jsonatad_request_duration_seconds_bucket",
            &labels,
            val,
        );
    }
    append_metric_u(
        &mut out,
        "jsonatad_request_duration_seconds_bucket",
        "le=\"+Inf\"",
        global.hist[BUCKET_COUNT - 1].load(Ordering::Relaxed),
    );
    append_seconds(
        &mut out,
        "jsonatad_request_duration_seconds_sum",
        "",
        global.sum_ns.load(Ordering::Relaxed),
    );
    append_metric_u(
        &mut out,
        "jsonatad_request_duration_seconds_count",
        "",
        global.count.load(Ordering::Relaxed),
    );
    append_metric(
        &mut out,
        "jsonatad_active_evaluations",
        "",
        global.active.load(Ordering::Relaxed),
    );
    append_metric_u(&mut out, "jsonatad_queue_length", "", queue_len as u64);
    append_metric_u(
        &mut out,
        "jsonatad_inflight_body_bytes",
        "",
        inflight_bytes as u64,
    );
    append_metric_u(
        &mut out,
        "jsonatad_log_lines_dropped_total",
        "",
        log_dropped,
    );

    let mut sorted: Vec<(&str, &Arc<RuleMetrics>)> =
        rules.iter().map(|(name, rm)| (name.as_str(), rm)).collect();
    sorted.sort_by(|a, b| a.0.cmp(b.0));
    for (name, rm) in &sorted {
        for (idx, slot) in rm.status.iter().enumerate() {
            let val = slot.load(Ordering::Relaxed);
            if val > 0 {
                let labels = format!("rule=\"{name}\",status=\"{idx}\"");
                append_metric_u(&mut out, "jsonatad_rule_requests_total", &labels, val);
            }
        }
    }
    for (name, rm) in &sorted {
        let rl = format!("rule=\"{name}\"");
        for (i, le) in BUCKET_LE.iter().enumerate() {
            let labels = format!("{rl},le=\"{le}\"");
            let val = rm.hist[i].load(Ordering::Relaxed);
            append_metric_u(
                &mut out,
                "jsonatad_rule_duration_seconds_bucket",
                &labels,
                val,
            );
        }
        let labels = format!("{rl},le=\"+Inf\"");
        append_metric_u(
            &mut out,
            "jsonatad_rule_duration_seconds_bucket",
            &labels,
            rm.hist[BUCKET_COUNT - 1].load(Ordering::Relaxed),
        );
        append_seconds(
            &mut out,
            "jsonatad_rule_duration_seconds_sum",
            &rl,
            rm.sum_ns.load(Ordering::Relaxed),
        );
        append_metric_u(
            &mut out,
            "jsonatad_rule_duration_seconds_count",
            &rl,
            rm.count.load(Ordering::Relaxed),
        );
        append_metric(
            &mut out,
            "jsonatad_active_evaluations",
            &rl,
            rm.active.load(Ordering::Relaxed),
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buckets_are_cumulative() {
        let g = GlobalMetrics::new();
        g.record_request(200, Duration::from_micros(500));
        g.record_request(404, Duration::from_millis(20));
        assert_eq!(g.hist[0].load(Ordering::Relaxed), 1);
        assert_eq!(g.hist[1].load(Ordering::Relaxed), 1);
        assert_eq!(g.hist[2].load(Ordering::Relaxed), 1);
        assert_eq!(g.hist[3].load(Ordering::Relaxed), 2);
        assert_eq!(g.hist[12].load(Ordering::Relaxed), 2);
        assert_eq!(g.count.load(Ordering::Relaxed), 2);
        assert_eq!(g.sum_ns.load(Ordering::Relaxed), 20_500_000);
        assert_eq!(g.status[200].load(Ordering::Relaxed), 1);
        assert_eq!(g.status[404].load(Ordering::Relaxed), 1);
    }

    #[test]
    fn renders_rules_and_omits_deleted() {
        let g = GlobalMetrics::new();
        g.record_request(200, Duration::from_millis(2));
        g.inc_active();
        let rm = Arc::new(RuleMetrics::new());
        rm.record_request(200, Duration::from_millis(2));
        rm.inc_active();
        let rules = vec![("demo".to_string(), rm)];
        let text = render(&g, 3, 4096, 2, &rules);
        assert!(text.contains("# TYPE jsonatad_requests_total counter"));
        assert!(text.contains("jsonatad_requests_total{status=\"200\"} 1"));
        assert!(text.contains("jsonatad_rule_requests_total{rule=\"demo\",status=\"200\"} 1"));
        assert!(text.contains("jsonatad_rule_duration_seconds_count{rule=\"demo\"} 1"));
        assert!(text.contains("jsonatad_active_evaluations{rule=\"demo\"} 1"));
        assert!(text.contains("jsonatad_active_evaluations 1"));
        assert!(text.contains("jsonatad_queue_length 3"));
        assert!(text.contains("jsonatad_inflight_body_bytes 4096"));
        assert!(text.contains("jsonatad_log_lines_dropped_total 2"));
        assert!(text.contains("jsonatad_request_duration_seconds_sum 0.002"));
        let text2 = render(&g, 0, 0, 0, &[]);
        assert!(!text2.contains("rule=\"demo\""));
    }

    #[test]
    fn active_never_underflows() {
        let g = GlobalMetrics::new();
        g.dec_active();
        assert_eq!(g.active.load(Ordering::Relaxed), 0);
        g.inc_active();
        g.dec_active();
        g.dec_active();
        assert_eq!(g.active.load(Ordering::Relaxed), 0);
    }
}
