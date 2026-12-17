//! Global lookup tables: loading, validation, resolution, shadowing, sharing.

#![allow(
    clippy::result_large_err,
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic
)]

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use jsonata::{Binding, Globals, Options, Session, compile};

static NEXT_TEMP: AtomicUsize = AtomicUsize::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(tag: &str) -> Self {
        let id = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("rust-jsonata-{tag}-{}-{id}", std::process::id()));
        fs::create_dir_all(&path).expect("create temp dir");
        TempDir { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn table_json(rows: usize) -> String {
    let mut out = String::from("[");
    for i in 0..rows {
        if i > 0 {
            out.push(',');
        }
        out.push_str(&format!(
            "{{\"code\":\"C{i}\",\"name\":\"Country Name {i}\",\"flag\":\"xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx\"}}"
        ));
    }
    out.push(']');
    out
}

fn small_json() -> String {
    let mut out = String::from("{\"k\":[1,2,3],\"big\":9007199254740993,\"o\":{");
    for i in 0..24 {
        if i > 0 {
            out.push(',');
        }
        out.push_str(&format!("\"k{i}\":{i}"));
    }
    out.push_str("}}");
    out
}

fn sample_dir() -> TempDir {
    let dir = TempDir::new("globals");
    let table = table_json(650);
    assert!(table.len() >= 70 * 1024, "table is {} bytes", table.len());
    fs::write(dir.path().join("table.json"), table).expect("write table");
    fs::write(dir.path().join("small.json"), small_json()).expect("write small");
    fs::write(dir.path().join("ignored.txt"), "not json").expect("write ignored");
    fs::create_dir_all(dir.path().join("sub.json")).expect("write subdir");
    dir
}

fn eval(expr: &str, globals: Option<&Globals>, session: &mut Session) -> Option<Vec<u8>> {
    let compiled = compile(expr.as_bytes()).expect("compile");
    let opts = Options {
        globals,
        ..Options::default()
    };
    compiled
        .eval_json(session, b"{}", &opts)
        .expect("evaluate")
        .map(<[u8]>::to_vec)
}

#[test]
fn load_install_and_shared_tables() {
    let dir = sample_dir();
    let globals = Globals::load_dir(dir.path()).expect("load globals");
    let mut session = Session::new();
    let expr = "[$count($table), $table[1].code, $small.k[2], $small.big, $small.o.k17]";
    let want = br#"[650,"C1",3,9007199254740993,17]"#;
    for _ in 0..3 {
        assert_eq!(
            eval(expr, Some(&globals), &mut session).as_deref(),
            Some(&want[..])
        );
    }

    // Only referenced names are resolved; the unreferenced 70 KB table is not
    // installed into the local store, so a tiny memory limit still succeeds.
    let compiled = compile(b"$small.k[0]").expect("compile tiny");
    let opts = Options {
        globals: Some(&globals),
        memory_limit: 2048,
        ..Options::default()
    };
    let out = compiled
        .eval_json(&mut session, b"{}", &opts)
        .expect("tiny eval")
        .map(<[u8]>::to_vec);
    assert_eq!(out.as_deref(), Some(&b"1"[..]));

    // Expressions without table references pay nothing and work with a base
    // attached to the session.
    let plain = compile(b"1 + 1").expect("compile plain");
    let out = plain
        .eval_json(&mut session, b"{}", &Options::default())
        .expect("plain eval");
    assert_eq!(out, Some(&b"2"[..]));
}

#[test]
fn bindings_and_assignments_shadow_globals() {
    let dir = sample_dir();
    let globals = Globals::load_dir(dir.path()).expect("load globals");
    let mut session = Session::new();
    let bindings = [Binding {
        name: b"small",
        json: b"7",
    }];
    let expr = compile(b"$small").expect("compile");
    let opts = Options {
        globals: Some(&globals),
        bindings: &bindings,
        ..Options::default()
    };
    let out = expr
        .eval_json(&mut session, b"{}", &opts)
        .expect("binding override")
        .map(<[u8]>::to_vec);
    assert_eq!(out.as_deref(), Some(&b"7"[..]));

    let assigned = compile(b"($small := 9; $small)").expect("compile assign");
    let assign_opts = Options {
        globals: Some(&globals),
        ..Options::default()
    };
    let out = assigned
        .eval_json(&mut session, b"{}", &assign_opts)
        .expect("assignment shadow")
        .map(<[u8]>::to_vec);
    assert_eq!(out.as_deref(), Some(&b"9"[..]));

    let param = compile(b"(function($small){$small}(11))").expect("compile lambda");
    let out = param
        .eval_json(&mut session, b"{}", &opts)
        .expect("parameter shadow")
        .map(<[u8]>::to_vec);
    assert_eq!(out.as_deref(), Some(&b"11"[..]));
}

#[test]
fn globals_are_send_sync_and_shared_across_threads() {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<Globals>();
    assert_eq!(std::mem::size_of::<Globals>(), std::mem::size_of::<usize>());
    let dir = sample_dir();
    let globals = Arc::new(Globals::load_dir(dir.path()).expect("load globals"));
    let cheap = (*globals).clone();
    let mut cheap_session = Session::new();
    assert_eq!(
        eval("$small.k[0]", Some(&cheap), &mut cheap_session).as_deref(),
        Some(&b"1"[..])
    );
    let want = br#"[650,"C1",3,9007199254740993,17]"#;
    let expr = Arc::new(
        compile(b"[$count($table), $table[1].code, $small.k[2], $small.big, $small.o.k17]")
            .expect("compile"),
    );
    let mut handles = Vec::new();
    for _ in 0..4 {
        let globals = Arc::clone(&globals);
        let expr = Arc::clone(&expr);
        handles.push(std::thread::spawn(move || {
            let mut session = Session::new();
            let opts = Options {
                globals: Some(&globals),
                ..Options::default()
            };
            for _ in 0..8 {
                let out = expr
                    .eval_json(&mut session, b"{}", &opts)
                    .expect("concurrent eval")
                    .map(<[u8]>::to_vec);
                assert_eq!(out.as_deref(), Some(&want[..]));
            }
        }));
    }
    for handle in handles {
        handle.join().expect("join");
    }
}

#[test]
fn validation_errors_name_the_file() {
    let bad_name = TempDir::new("badname");
    fs::write(bad_name.path().join("bad-name.json"), "{}").expect("write");
    let err = Globals::load_dir(bad_name.path()).expect_err("invalid name");
    assert!(err.to_string().contains("bad-name.json"), "{err}");

    let bad_json = TempDir::new("badjson");
    fs::write(bad_json.path().join("t.json"), "{bad").expect("write");
    let err = Globals::load_dir(bad_json.path()).expect_err("invalid json");
    assert!(err.to_string().contains("t.json"), "{err}");

    assert!(Globals::load_dir("").is_err());
    assert!(Globals::load_dir("/definitely/not/a/real/dir").is_err());
    assert!(Globals::from_pairs([(b"bad-name".as_slice(), b"{}".as_slice())]).is_err());
    assert!(Globals::from_pairs([(b"t".as_slice(), b"{bad".as_slice())]).is_err());
}
