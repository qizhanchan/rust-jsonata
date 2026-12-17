//! Shared read-only global lookup tables loaded once at startup.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use jsonata_parser::NodeKind;
use jsonata_value::{FrozenStore, ObjBuilder, Store, Val, decode};

use crate::err::{Error, Fault};

#[derive(Debug)]
pub(crate) struct GlobalsInner {
    pub(crate) frozen: Arc<FrozenStore>,
    pub(crate) tables: HashMap<Vec<u8>, Val>,
}

/// An immutable set of named JSON lookup tables loaded once and shared
/// between evaluations.
///
/// Clones are cheap and share the same frozen table store. Only tables whose
/// names are referenced by an expression are exposed to that evaluation.
#[derive(Clone, Debug)]
pub struct Globals {
    pub(crate) inner: Arc<GlobalsInner>,
}

impl Globals {
    /// Loads every `<name>.json` file in `dir` as a global table.
    ///
    /// Non-JSON files and subdirectories are ignored. Binding names must be
    /// valid JSONata variable names and file contents must be valid JSON;
    /// errors identify the offending file.
    pub fn load_dir<P: AsRef<Path>>(dir: P) -> Result<Self, Error> {
        let dir = dir.as_ref();
        if dir.as_os_str().is_empty() {
            return Err(library_error("bindings directory is empty"));
        }
        let read = std::fs::read_dir(dir).map_err(|err| {
            library_error(format!(
                "cannot read bindings directory {}: {err}",
                dir.display()
            ))
        })?;
        let mut files: Vec<PathBuf> = Vec::new();
        for entry in read {
            let entry = entry.map_err(|err| {
                library_error(format!(
                    "cannot read bindings directory {}: {err}",
                    dir.display()
                ))
            })?;
            let path = entry.path();
            if path.is_dir() {
                continue;
            }
            let Some(file_name) = path.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            if file_name.len() <= 5 || !file_name.ends_with(".json") {
                continue;
            }
            files.push(path);
        }
        files.sort();
        let mut entries = Vec::with_capacity(files.len());
        for path in files {
            let Some(file_name) = path.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            let name_text = file_name.strip_suffix(".json").unwrap_or(file_name);
            let name = name_text.as_bytes().to_vec();
            if !valid_binding_name(&name) {
                return Err(library_error(format!(
                    "invalid binding name in file {file_name}"
                )));
            }
            let data = std::fs::read(&path).map_err(|err| {
                library_error(format!("cannot read bindings file {file_name}: {err}"))
            })?;
            entries.push((name, data, file_name.to_string()));
        }
        build_globals(entries)
    }

    /// Builds tables from `(name, JSON bytes)` pairs.
    ///
    /// Names must be valid JSONata variable names (without the leading `$`)
    /// and values must be valid JSON.
    pub fn from_pairs<I, N, J>(pairs: I) -> Result<Self, Error>
    where
        I: IntoIterator<Item = (N, J)>,
        N: AsRef<[u8]>,
        J: AsRef<[u8]>,
    {
        let mut entries = Vec::new();
        for (name, json) in pairs {
            let name = name.as_ref();
            let json = json.as_ref();
            let label = format!("{}.json", String::from_utf8_lossy(name));
            if !valid_binding_name(name) {
                return Err(library_error(format!(
                    "invalid binding name in file {label}"
                )));
            }
            entries.push((name.to_vec(), json.to_vec(), label));
        }
        build_globals(entries)
    }

    pub(crate) fn from_frozen(
        frozen: Arc<FrozenStore>,
        names: Vec<Vec<u8>>,
        roots: Vec<Val>,
    ) -> Self {
        let mut tables = HashMap::with_capacity(names.len());
        for (name, root) in names.into_iter().zip(roots) {
            tables.entry(name).or_insert(root);
        }
        Globals {
            inner: Arc::new(GlobalsInner { frozen, tables }),
        }
    }

    pub(crate) fn frozen(&self) -> &Arc<FrozenStore> {
        &self.inner.frozen
    }

    pub(crate) fn get(&self, name: &[u8]) -> Option<Val> {
        self.inner.tables.get(name).copied()
    }

    pub(crate) fn any_ref(&self, refs: &[Vec<u8>]) -> bool {
        refs.iter()
            .any(|name| self.inner.tables.contains_key(name.as_slice()))
    }
}

fn build_globals(entries: Vec<(Vec<u8>, Vec<u8>, String)>) -> Result<Globals, Error> {
    let mut store = Store::new(0);
    let mut names = Vec::with_capacity(entries.len());
    let mut roots = Vec::with_capacity(entries.len());
    for (name, data, label) in entries {
        let root = decode(&mut store, &data).map_err(|err| {
            library_error(format!("invalid JSON in bindings file {label}: {err}"))
        })?;
        names.push(name);
        roots.push(root);
    }
    let frozen = store
        .freeze(&mut roots)
        .map_err(|err| library_error(format!("cannot freeze bindings tables: {err}")))?;
    let mut tables = HashMap::with_capacity(names.len());
    for (name, root) in names.into_iter().zip(roots) {
        tables.entry(name).or_insert(root);
    }
    Ok(Globals {
        inner: Arc::new(GlobalsInner {
            frozen: Arc::new(frozen),
            tables,
        }),
    })
}

fn library_error(message: impl Into<String>) -> Error {
    let mut err = Error::new(crate::err::ErrorCode::U1005);
    err.set_message_text(message.into());
    err.finalize()
}

/// Reports whether `name` (without `$`) is a valid JSONata variable name.
pub(crate) fn valid_binding_name(name: &[u8]) -> bool {
    if name.is_empty() || name.len() > 128 {
        return false;
    }
    let mut src = Vec::with_capacity(name.len() + 1);
    src.push(b'$');
    src.extend_from_slice(name);
    let Ok(program) = jsonata_parser::parse(&src) else {
        return false;
    };
    let Some(root) = program.node(program.root()) else {
        return false;
    };
    matches!(
        root.kind,
        NodeKind::Variable { symbol } if program.symbol_bytes(symbol) == name
    )
}

/// Collects the names of variables an expression may resolve from `Globals`.
pub(crate) fn collect_global_refs(program: &jsonata_parser::Program) -> Vec<Vec<u8>> {
    let nodes = program.nodes();
    let mut skip = vec![false; nodes.len()];
    for node in nodes {
        match node.kind {
            NodeKind::Lambda { arguments, .. } => {
                for &param in program.node_list(arguments) {
                    let idx = param.index();
                    if let Some(cell) = skip.get_mut(idx) {
                        *cell = true;
                    }
                }
            }
            NodeKind::Bind { lhs, .. } => {
                let idx = lhs.index();
                if program
                    .node(lhs)
                    .is_some_and(|n| matches!(n.kind, NodeKind::Variable { .. }))
                    && let Some(cell) = skip.get_mut(idx)
                {
                    *cell = true;
                }
            }
            _ => {}
        }
    }
    let mut seen = HashSet::new();
    let mut refs = Vec::new();
    for (index, node) in nodes.iter().enumerate() {
        if skip.get(index).copied().unwrap_or(false) {
            continue;
        }
        if let NodeKind::Variable { symbol } = node.kind {
            let name = program.symbol_bytes(symbol);
            if name.is_empty() {
                continue;
            }
            if seen.insert(name.to_vec()) {
                refs.push(name.to_vec());
            }
        }
    }
    refs
}

/// Copies a value between stores without preserving shared identity.
pub(crate) fn copy_value(src: &Store, dst: &mut Store, value: Val) -> Result<Val, Fault> {
    stacker::maybe_grow(64 * 1024, 1024 * 1024, || copy_value_inner(src, dst, value))
}

fn copy_value_inner(src: &Store, dst: &mut Store, value: Val) -> Result<Val, Fault> {
    match value {
        Val::Str(s) => {
            let copy = dst.put_bytes(src.bytes(s)).map_err(value_error)?;
            Ok(Val::Str(copy))
        }
        Val::Big(s) => {
            let copy = dst.put_bytes(src.bytes(s)).map_err(value_error)?;
            Ok(Val::Big(copy))
        }
        Val::Arr(id) => {
            let len = src.arr_len_at(id);
            let mut items = Vec::with_capacity(len);
            for i in 0..len {
                let item = src.arr_at_id(id, i);
                items.push(copy_value_inner(src, dst, item)?);
            }
            let flags = src.arr_flags_at(id);
            dst.put_arr(&items, flags).map_err(value_error)
        }
        Val::Obj(id) => {
            let len = src.obj_len_at(id);
            let mut builder = ObjBuilder::new();
            for i in 0..len {
                let Some(entry) = src.obj_entry(value, i).copied() else {
                    continue;
                };
                let copied = copy_value_inner(src, dst, entry.val)?;
                builder
                    .add(dst, src.bytes(entry.key), copied)
                    .map_err(value_error)?;
            }
            dst.put_obj(&builder).map_err(value_error)
        }
        other => Ok(other),
    }
}

fn value_error(err: jsonata_value::Error) -> Fault {
    Fault::from_value(err).finalize()
}
