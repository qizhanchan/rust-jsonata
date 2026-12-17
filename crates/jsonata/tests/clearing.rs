//! Clearing pooled maps must be proportional to live entries, not capacity.

#![allow(
    clippy::result_large_err,
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic
)]

use std::time::{Duration, Instant};

use jsonata::{Options, Session, compile};

#[test]
fn grouping_clear_cost_tracks_live_entries() {
    let small = compile(br#"[1..4].{"k": $string($)}"#).expect("compile small");
    let large = compile(br#"[1..200000].{"k": $string($)}"#).expect("compile large");
    let opts = Options::default();
    let mut session = Session::new();
    for _ in 0..16 {
        let out = small.eval_json(&mut session, b"", &opts).expect("warm-up");
        assert!(out.is_some());
    }
    let before_start = Instant::now();
    for _ in 0..1000 {
        let _ = small
            .eval_json(&mut session, b"", &opts)
            .expect("small before");
    }
    let before = before_start.elapsed();

    let big = large
        .eval_json(&mut session, b"", &opts)
        .expect("large grouping");
    assert!(big.is_some());

    let after_start = Instant::now();
    for _ in 0..1000 {
        let _ = small
            .eval_json(&mut session, b"", &opts)
            .expect("small after");
    }
    let after = after_start.elapsed();

    // Also verify distinct's pooled map stays correct after the large map was
    // retained in the pool.
    let distinct = compile(b"$distinct([1,2,1,3,2,4,1])").expect("compile distinct");
    let out = distinct
        .eval_json(&mut session, b"", &opts)
        .expect("distinct after large");
    assert_eq!(out, Some(&b"[1,2,3,4]"[..]));

    let allowed = before
        .saturating_mul(4)
        .saturating_add(Duration::from_millis(80));
    assert!(
        after <= allowed,
        "after large grouping 1000 small groupings took {after:?}, before took {before:?} (allowed {allowed:?})"
    );
    println!("clearing: before={before:?} after={after:?} allowed={allowed:?}");
}
