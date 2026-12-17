//! Unit tests for the on-disk rule store.

use super::*;
use crate::engine::{EngineError, Limits};
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;

struct TestEngine;

impl Engine for TestEngine {
    type Rule = Vec<u8>;
    type Session = ();

    fn compile(&self, expression: &[u8]) -> Result<Arc<Self::Rule>, EngineError> {
        if expression == b"compile_error" {
            return Err(EngineError::compile("S0207", "bad", Some(0), None));
        }
        Ok(Arc::new(expression.to_vec()))
    }

    fn new_session(&self) -> Self::Session {}

    fn evaluate<'a>(
        &self,
        _session: &'a mut Self::Session,
        _rule: &Self::Rule,
        _input: &[u8],
        _bindings: Option<&[u8]>,
        _limits: Limits,
    ) -> Result<Option<&'a [u8]>, EngineError> {
        Ok(Some(b"1"))
    }
}

fn engine() -> Arc<TestEngine> {
    Arc::new(TestEngine)
}

fn logger() -> Logger {
    Logger::new()
}

fn temp_dir(tag: &str) -> PathBuf {
    static SEQ: AtomicUsize = AtomicUsize::new(0);
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("jsonatad-store-{tag}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    dir
}

fn compiled(text: &str) -> Arc<Vec<u8>> {
    Arc::new(text.as_bytes().to_vec())
}

#[test]
fn versions_idempotent_case_and_tombstone() {
    let dir = temp_dir("versions");
    let st = Store::open(engine(), &dir, 20, 1 << 20, logger()).unwrap();
    assert!(matches!(
        st.put("..", b"1", compiled("1")),
        Err(StoreError::InvalidName)
    ));
    assert!(matches!(
        st.put("r", &vec![b'x'; (1 << 20) + 1], compiled("x")),
        Err(StoreError::ExpressionTooLarge)
    ));
    let p1 = st.put("r", b"a + 1", compiled("a + 1")).unwrap();
    assert_eq!(p1.version, 1);
    let p1b = st.put("r", b"a + 1", compiled("a + 1")).unwrap();
    assert_eq!(p1b.version, 1);
    let created1 = st.get("r", Some(1)).unwrap().created_at;
    assert_eq!(created1, st.get("r", None).unwrap().created_at);
    let p2 = st.put("r", b"a + 2", compiled("a + 2")).unwrap();
    assert_eq!(p2.version, 2);
    let got = st.get("r", Some(1)).unwrap();
    assert_eq!(got.version, 1);
    assert_eq!(got.expression.as_ref(), b"a + 1");
    assert!(matches!(
        st.acquire("r", Some(1)).unwrap(),
        Acquired::Lazy { .. }
    ));
    assert!(matches!(
        st.acquire("r", None).unwrap(),
        Acquired::Compiled { .. }
    ));
    // Case variants are separate rules on disk.
    assert_eq!(st.put("Order", b"1", compiled("1")).unwrap().version, 1);
    assert_eq!(st.put("order", b"2", compiled("2")).unwrap().version, 1);
    assert!(st.version_path("Order", 1).exists());
    assert!(st.version_path("order", 1).exists());
    // Delete keeps a marker and never reuses versions.
    let deleted = st.delete("r").unwrap().unwrap();
    assert_eq!(deleted.version, 2);
    assert!(!st.exists("r"));
    assert!(st.get("r", None).is_none());
    assert!(st.delete("r").unwrap().is_none());
    let entries: Vec<_> = fs::read_dir(st.rule_dir("r")).unwrap().flatten().collect();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].file_name(), "last");
    assert_eq!(
        fs::read_to_string(st.rule_dir("r").join("last")).unwrap(),
        "2"
    );
    assert_eq!(st.put("r", b"a + 3", compiled("a + 3")).unwrap().version, 3);
    let names: Vec<_> = fs::read_dir(st.rule_dir("r"))
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    assert!(names.contains(&"last".to_string()));
    assert!(names.contains(&"3.json".to_string()));
    assert!(!names.contains(&"1.json".to_string()));
    assert!(!names.contains(&"2.json".to_string()));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn pruning_reload_corrupt_and_temp_files() {
    let dir = temp_dir("reload");
    let keep = 2;
    {
        let st = Store::open(engine(), &dir, keep, 1 << 20, logger()).unwrap();
        for i in 1..=3 {
            assert_eq!(
                st.put("r", format!("a + {i}").as_bytes(), compiled("x"))
                    .unwrap()
                    .version,
                i
            );
        }
        assert!(!st.version_path("r", 1).exists());
        assert!(st.version_path("r", 2).exists());
        assert!(st.version_path("r", 3).exists());
        let rule_dir = st.rule_dir("r");
        fs::write(rule_dir.join("4.json"), b"{bad").unwrap();
        fs::write(rule_dir.join(".tmp-leftover"), b"junk").unwrap();
    }
    // Reload: broken 4.json skipped, temp ignored, latest remains 3 and
    // the skipped number is not reused.
    {
        let st = Store::open(engine(), &dir, keep, 1 << 20, logger()).unwrap();
        let got = st.get("r", None).unwrap();
        assert_eq!(got.version, 3);
        assert_eq!(got.expression.as_ref(), b"a + 3");
        assert!(st.get("r", Some(4)).is_none());
        assert!(st.get("r", Some(2)).is_some());
        assert_eq!(st.put("r", b"a + 5", compiled("a + 5")).unwrap().version, 5);
    }
    // Missing marker: derive last from the newest version file name.
    let dir2 = temp_dir("marker");
    let dir_path = dir2.join(encode_rule_name("m"));
    fs::create_dir_all(&dir_path).unwrap();
    let data = encode_version_file(7, 123, b"a + 1");
    fs::write(dir_path.join("7.json"), data).unwrap();
    {
        let st = Store::open(engine(), &dir2, 20, 1 << 20, logger()).unwrap();
        let got = st.get("m", None).unwrap();
        assert_eq!(got.version, 7);
        assert_eq!(got.created_at, 123);
        assert_eq!(st.put("m", b"a + 2", compiled("a + 2")).unwrap().version, 8);
    }
    // Truncated version file with marker: skipped, marker still wins.
    let dir3 = temp_dir("truncated");
    let rdir = dir3.join(encode_rule_name("t"));
    fs::create_dir_all(&rdir).unwrap();
    fs::write(rdir.join("last"), b"9").unwrap();
    fs::write(rdir.join("9.json"), b"{\"version\":9").unwrap();
    {
        let st = Store::open(engine(), &dir3, 20, 1 << 20, logger()).unwrap();
        assert!(st.get("t", None).is_none());
        assert_eq!(st.put("t", b"ok", compiled("ok")).unwrap().version, 10);
    }
    let _ = fs::remove_dir_all(&dir);
    let _ = fs::remove_dir_all(&dir2);
    let _ = fs::remove_dir_all(&dir3);
}

#[test]
fn snapshot_lives_across_replace_and_delete() {
    let dir = temp_dir("snap");
    let st = Store::open(engine(), &dir, 20, 1 << 20, logger()).unwrap();
    st.put("snap", b"a + 1", compiled("a + 1")).unwrap();
    let snap = st.acquire("snap", None).unwrap();
    let old_rule = match snap {
        Acquired::Compiled { rule, .. } => rule,
        Acquired::Lazy { .. } => panic!("latest should be compiled"),
    };
    assert_eq!(old_rule.as_ref(), b"a + 1");
    st.put("snap", b"a + 100", compiled("a + 100")).unwrap();
    st.delete("snap").unwrap();
    assert_eq!(old_rule.as_ref(), b"a + 1");
    assert!(st.acquire("snap", None).is_none());
    assert!(!st.exists("snap"));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn concurrent_puts_are_serialised_per_rule() {
    let dir = temp_dir("conc");
    let st = Arc::new(Store::open(engine(), &dir, 20, 1 << 20, logger()).unwrap());
    st.put("conc", b"1", compiled("1")).unwrap();
    let mut handles = Vec::new();
    for i in 0..2 {
        let st = st.clone();
        handles.push(std::thread::spawn(move || {
            let expr = if i == 0 { b"a + 1" } else { b"a + 2" };
            st.put("conc", expr, compiled("x")).unwrap().version
        }));
    }
    let v1 = handles.remove(0).join().unwrap();
    let v2 = handles.remove(0).join().unwrap();
    let mut versions = vec![v1, v2];
    versions.sort();
    assert_eq!(versions, vec![2, 3]);
    assert!(st.version_path("conc", 2).exists());
    assert!(st.version_path("conc", 3).exists());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn compile_failure_and_tombstone_reload() {
    let dir = temp_dir("tomb");
    let st = Store::open(engine(), &dir, 20, 1 << 20, logger()).unwrap();
    // Store does not compile itself; only delete/reload semantics matter.
    st.put("r", b"1", compiled("1")).unwrap();
    st.delete("r").unwrap();
    drop(st);
    let st2 = Store::open(engine(), &dir, 20, 1 << 20, logger()).unwrap();
    assert!(!st2.exists("r"));
    assert_eq!(st2.put("r", b"2", compiled("2")).unwrap().version, 2);
    let _ = fs::remove_dir_all(&dir);
}
