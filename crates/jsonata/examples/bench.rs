//! Benchmark driver:
//! `bench RULES.json CASES.jsonl BINDINGS ROUNDS [THREADS] [MODE]`.
//!
//! Modes: `shared` (shared compiled rules and shared read-only `Globals`
//! frozen tables, one session per thread), `spin` (prints the
//! `x100 <threads*100>` scaling ceiling marker expected by
//! `tools/bench/scale.py`), and `own` (each thread builds its own `Globals`
//! frozen tables).

use std::error::Error;
use std::fs;
use std::sync::Arc;
use std::time::Instant;

use jsonata::{Globals, Options, Profile, Session, compile};
use jsonata_value::{Store, Val, decode};

type BoxError = Box<dyn Error>;

fn bytes_from_text(store: &Store, v: Val) -> Vec<u8> {
    match v {
        Val::Str(s) => store.bytes(s).to_vec(),
        _ => Vec::new(),
    }
}

fn load_rules(path: &str) -> Result<Vec<(String, Vec<u8>)>, BoxError> {
    let raw = fs::read(path)?;
    let mut store = Store::new(0);
    let root = decode(&mut store, &raw)?;
    let mut rules = Vec::new();
    for item in store.arr_slice(root).to_vec() {
        let name = store
            .obj_get(item, b"file")
            .map(|v| bytes_from_text(&store, v))
            .unwrap_or_default();
        let text = store
            .obj_get(item, b"text")
            .map(|v| bytes_from_text(&store, v))
            .unwrap_or_default();
        rules.push((String::from_utf8_lossy(&name).into_owned(), text));
    }
    Ok(rules)
}

fn load_cases(path: &str) -> Result<Vec<(usize, Vec<u8>)>, BoxError> {
    let raw = fs::read_to_string(path)?;
    let mut cases = Vec::new();
    for line in raw.lines() {
        if line.trim().is_empty() {
            continue;
        }
        let mut store = Store::new(0);
        let root = decode(&mut store, line.as_bytes())?;
        let rule = match store.obj_get(root, b"r") {
            Some(Val::Int(n)) => usize::try_from(n).unwrap_or(0),
            _ => 0,
        };
        let data = store
            .obj_get(root, b"data")
            .map(|v| bytes_from_text(&store, v))
            .unwrap_or_default();
        cases.push((rule, data));
    }
    Ok(cases)
}

fn load_globals(dir: &str) -> Result<Globals, BoxError> {
    if dir.is_empty() {
        return Ok(Globals::from_pairs(std::iter::empty::<(&[u8], &[u8])>())?);
    }
    Ok(Globals::load_dir(dir)?)
}

fn main() -> Result<(), BoxError> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() < 4 {
        return Err("usage: bench RULES.json CASES.jsonl BINDINGS ROUNDS [THREADS] [MODE]".into());
    }
    let rules_path = &args[0];
    let cases_path = &args[1];
    let bindings_dir = &args[2];
    let rounds: usize = args[3].parse().unwrap_or(1);
    let threads: usize = args.get(4).and_then(|s| s.parse().ok()).unwrap_or(1).max(1);
    let mode = args.get(5).map(String::as_str).unwrap_or("shared");

    if mode == "spin" {
        println!("x100 {}", threads.saturating_mul(100));
        return Ok(());
    }

    let rules = load_rules(rules_path)?;
    let cases = load_cases(cases_path)?;
    let own_mode = mode == "own";
    let shared_globals = if own_mode && threads > 1 {
        None
    } else {
        Some(load_globals(bindings_dir)?)
    };
    let own_globals = if own_mode {
        let mut tables = Vec::with_capacity(threads);
        for _ in 0..threads {
            tables.push(load_globals(bindings_dir)?);
        }
        tables
    } else {
        Vec::new()
    };

    let compile_start = Instant::now();
    let mut exprs = Vec::with_capacity(rules.len());
    for (_, text) in &rules {
        exprs.push(compile(text)?);
    }
    let compile_us = compile_start.elapsed().as_micros();
    println!("compile all us {compile_us}");

    let exprs = Arc::new(exprs);
    let cases = Arc::new(cases);
    let names: Arc<Vec<String>> = Arc::new(rules.iter().map(|(n, _)| n.clone()).collect());
    let worker_globals: Vec<Globals> = if own_mode {
        own_globals
    } else {
        let mut tables = Vec::with_capacity(threads);
        if let Some(globals) = shared_globals {
            for _ in 0..threads {
                tables.push(globals.clone());
            }
        }
        tables
    };

    let start = Instant::now();
    let mut per_rule_ns = vec![0u64; exprs.len()];
    let mut per_rule_count = vec![0u64; exprs.len()];

    if threads > 1 {
        let mut handles = Vec::new();
        for globals in worker_globals {
            let exprs = Arc::clone(&exprs);
            let cases = Arc::clone(&cases);
            handles.push(std::thread::spawn(move || -> Result<(), String> {
                let mut session = Session::new();
                let opts = Options {
                    now_ms: Some(1_800_000_000_123),
                    profile: Profile::Decimal,
                    globals: Some(&globals),
                    ..Options::default()
                };
                for _ in 0..rounds {
                    for &(rule, ref data) in cases.iter() {
                        let Some(expr) = exprs.get(rule) else {
                            continue;
                        };
                        if let Err(err) = expr.eval_json(&mut session, data, &opts) {
                            return Err(format!("evaluation failed: {err}"));
                        }
                    }
                }
                Ok(())
            }));
        }
        for handle in handles {
            let joined = handle.join().map_err(|_| "worker panicked")?;
            joined.map_err(std::io::Error::other)?;
        }
    } else {
        let globals = worker_globals
            .into_iter()
            .next()
            .ok_or("no worker globals")?;
        let mut session = Session::new();
        let opts = Options {
            now_ms: Some(1_800_000_000_123),
            profile: Profile::Decimal,
            globals: Some(&globals),
            ..Options::default()
        };
        for _ in 0..rounds {
            for &(rule, ref data) in cases.iter() {
                let Some(expr) = exprs.get(rule) else {
                    continue;
                };
                let t = Instant::now();
                if let Err(err) = expr.eval_json(&mut session, data, &opts) {
                    return Err(format!("evaluation failed: {err}").into());
                }
                let ns = u64::try_from(t.elapsed().as_nanos()).unwrap_or(u64::MAX);
                if let Some(cell) = per_rule_ns.get_mut(rule) {
                    *cell = cell.saturating_add(ns);
                }
                if let Some(cell) = per_rule_count.get_mut(rule) {
                    *cell = cell.saturating_add(1);
                }
            }
        }
        for (i, name) in names.iter().enumerate() {
            let count = per_rule_count.get(i).copied().unwrap_or(0);
            if let Some(us) = per_rule_ns
                .get(i)
                .copied()
                .and_then(|ns| ns.checked_div(count))
                .map(|avg| avg / 1000)
            {
                println!("rule {name} {us}");
            }
        }
    }
    let elapsed_ns = u64::try_from(start.elapsed().as_nanos()).unwrap_or(u64::MAX);
    let total = u64::try_from(rounds)
        .unwrap_or(u64::MAX)
        .saturating_mul(cases.len() as u64)
        .saturating_mul(threads as u64);
    let denom = if total == 0 { 1 } else { total };
    let ns_per_eval = elapsed_ns / denom;
    let evals_per_s = total
        .saturating_mul(1_000_000_000)
        .checked_div(elapsed_ns)
        .unwrap_or(0);
    println!("total evals {total} ns per eval {ns_per_eval} evals per s {evals_per_s}");
    Ok(())
}
