//! Runs the V8-recorded golden corpus in testdata/regex/golden.jsonl.

use jsonata_regex::{Budget, Regex, Scratch};
use serde_json::Value;

fn span(v: &Value) -> Option<(usize, usize)> {
    let arr = v.as_array()?;
    if arr.len() != 2 {
        return None;
    }
    let a = usize::try_from(arr.first()?.as_i64()?).ok()?;
    let b = usize::try_from(arr.get(1)?.as_i64()?).ok()?;
    Some((a, b))
}

#[test]
fn golden_jsonl() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../testdata/regex/golden.jsonl"
    );
    let data = match std::fs::read_to_string(path) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("cannot read golden file {path}: {e}");
            return;
        }
    };
    let mut total = 0usize;
    let mut valid = 0usize;
    let mut invalid = 0usize;
    let mut failures = Vec::new();
    let mut sc = Scratch::new();
    let mut budget = Budget::new(1u64 << 60);
    for (ln, line) in data.lines().enumerate() {
        if line.is_empty() {
            continue;
        }
        let Ok(tc) = serde_json::from_str::<Value>(line) else {
            failures.push(format!("line {}: bad JSON", ln + 1));
            continue;
        };
        let p = tc.get("p").and_then(Value::as_str).unwrap_or("");
        let f = tc.get("f").and_then(Value::as_str).unwrap_or("");
        let s = tc.get("s").and_then(Value::as_str).unwrap_or("");
        let from = tc
            .get("i")
            .and_then(Value::as_i64)
            .and_then(|x| usize::try_from(x).ok())
            .unwrap_or(0);
        let is_err = tc.get("e").and_then(Value::as_bool).unwrap_or(false);
        total += 1;
        if is_err {
            invalid += 1;
            match Regex::new(p.as_bytes(), f.as_bytes()) {
                Ok(_) => failures.push(format!(
                    "case {}: /{}/{}: expected compile error",
                    ln + 1,
                    p,
                    f
                )),
                Err(e) => {
                    if e.code() != "S0300" {
                        failures.push(format!(
                            "case {}: /{}/{}: error code {}, want S0300",
                            ln + 1,
                            p,
                            f,
                            e.code()
                        ));
                    }
                    if e.offset() > p.len() {
                        failures.push(format!(
                            "case {}: /{}/{}: offset {} beyond pattern len {}",
                            ln + 1,
                            p,
                            f,
                            e.offset(),
                            p.len()
                        ));
                    }
                }
            }
            continue;
        }
        let re = match Regex::new(p.as_bytes(), f.as_bytes()) {
            Ok(re) => re,
            Err(e) => {
                failures.push(format!(
                    "case {}: /{}/{}: compile error: {} (text {:?})",
                    ln + 1,
                    p,
                    f,
                    e,
                    s
                ));
                continue;
            }
        };
        valid += 1;
        budget.reset(1u64 << 60);
        let ok = match re.find_at(s.as_bytes(), from, &mut sc, &mut budget) {
            Ok(ok) => ok,
            Err(e) => {
                failures.push(format!(
                    "case {}: /{}/{} text {:?}: exec error: {}",
                    ln + 1,
                    p,
                    f,
                    s,
                    e
                ));
                continue;
            }
        };
        let want = match tc.get("m") {
            Some(Value::Array(_)) => tc.get("m").and_then(span),
            _ => None,
        };
        if want.is_none() {
            if ok {
                failures.push(format!(
                    "case {}: /{}/{} text {:?} from {}: got match {:?}, want no match",
                    ln + 1,
                    p,
                    f,
                    s,
                    from,
                    sc.match_span()
                ));
            }
            continue;
        }
        let want_span = match want {
            Some(w) => w,
            None => continue,
        };
        if !ok {
            failures.push(format!(
                "case {}: /{}/{} text {:?} from {}: no match, want {:?}",
                ln + 1,
                p,
                f,
                s,
                from,
                want_span
            ));
            continue;
        }
        let got = sc.match_span();
        if got != Some(want_span) {
            failures.push(format!(
                "case {}: /{}/{} text {:?} from {}: match {:?}, want {:?}",
                ln + 1,
                p,
                f,
                s,
                from,
                got,
                want_span
            ));
            continue;
        }
        let want_groups = tc
            .get("g")
            .and_then(Value::as_array)
            .map(|v| v.as_slice())
            .unwrap_or(&[]);
        if sc.group_count() != want_groups.len() {
            failures.push(format!(
                "case {}: /{}/{} text {:?}: {} groups, want {}",
                ln + 1,
                p,
                f,
                s,
                sc.group_count(),
                want_groups.len()
            ));
            continue;
        }
        for (gi, eg) in want_groups.iter().enumerate() {
            let g = sc.group(gi + 1);
            let expected = span(eg);
            if g != expected {
                failures.push(format!(
                    "case {}: /{}/{} text {:?}: group {} = {:?}, want {:?}",
                    ln + 1,
                    p,
                    f,
                    s,
                    gi + 1,
                    g,
                    expected
                ));
            }
        }
    }
    eprintln!("golden: total {total}, valid {valid}, invalid {invalid}");
    if !failures.is_empty() {
        let show = failures.len().min(60);
        for f in failures.iter().take(show) {
            eprintln!("{f}");
        }
        assert!(
            failures.is_empty(),
            "{} golden failures (showed {})",
            failures.len(),
            show
        );
    }
    assert!(total >= 5000, "golden has only {total} cases");
}
