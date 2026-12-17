//! On-disk rule store: atomic versioned files, tombstones, and snapshots.
//!
//! Each rule owns one directory named by [`encode_rule_name`]. Every version
//! is one JSON file written through a temporary file, `fsync`, rename, and
//! directory `fsync`. A `last` marker survives deletion so version numbers are
//! never reused. Only the newest version of a rule stays compiled; older
//! versions are recompiled lazily and placed in a small LRU cache.

use std::collections::HashMap;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, RwLock};

use jsonata_value::{Store as ValueStore, Val};

use crate::cache::{CompiledCache, DEFAULT_CACHE_CAPACITY};
use crate::engine::Engine;
use crate::fsutil::{now_millis, sync_dir, write_file_atomic};
use crate::logger::{LogValue, Logger};
use crate::metrics::RuleMetrics;
use crate::names::{decode_rule_name, encode_rule_name, valid_name};

/// Errors that can come out of store operations.
#[derive(Debug)]
pub enum StoreError {
    /// Rule name failed validation.
    InvalidName,
    /// Expression exceeded the configured size limit.
    ExpressionTooLarge,
    /// Version counter would overflow.
    VersionOverflow,
    /// Filesystem failure.
    Io(std::io::Error),
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidName => f.write_str("invalid rule name"),
            Self::ExpressionTooLarge => f.write_str("expression too large"),
            Self::VersionOverflow => f.write_str("version counter overflow"),
            Self::Io(e) => write!(f, "I/O error: {e}"),
        }
    }
}

impl std::error::Error for StoreError {}

impl From<std::io::Error> for StoreError {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}

#[derive(Clone)]
struct VersionMeta {
    number: u64,
    created_at: u64,
    text: Arc<[u8]>,
}

struct RuleState<R> {
    name: Arc<str>,
    last: u64,
    versions: Vec<VersionMeta>,
    latest: Option<Arc<R>>,
    metrics: Arc<RuleMetrics>,
}

impl<R> RuleState<R> {
    fn exists(&self) -> bool {
        !self.versions.is_empty()
    }

    fn find(&self, version: Option<u64>) -> Option<usize> {
        match version {
            None | Some(0) => self.versions.len().checked_sub(1),
            Some(v) => self.versions.iter().position(|m| m.number == v),
        }
    }
}

type RuleTable<R> = HashMap<String, Arc<RuleState<R>>>;

/// One stored rule version as returned by [`Store::get`].
pub struct RuleVersionInfo {
    /// Rule name.
    pub name: String,
    /// Requested version number.
    pub version: u64,
    /// Latest version number of the rule.
    pub latest_version: u64,
    /// Creation time in Unix milliseconds.
    pub created_at: u64,
    /// Exact expression source bytes (possibly WTF-8).
    pub expression: Arc<[u8]>,
}

/// One rule summary as returned by [`Store::list`].
pub struct RuleInfo {
    /// Rule name.
    pub name: String,
    /// Latest version number.
    pub latest_version: u64,
    /// Latest version creation time in Unix milliseconds.
    pub updated_at: u64,
}

/// Result of a successful put.
pub struct PutOutcome {
    /// Version number assigned (existing one for an idempotent upload).
    pub version: u64,
    /// Metrics handle for the rule.
    pub metrics: Arc<RuleMetrics>,
}

/// Result of a successful deletion.
pub struct DeleteOutcome {
    /// Metrics handle that was attached to the deleted rule.
    pub metrics: Arc<RuleMetrics>,
    /// Latest version number that was deleted.
    pub version: u64,
}

/// Snapshot obtained for evaluation. `Compiled` carries a ready rule;
/// `Lazy` carries expression text for an old version and should be compiled on
/// a worker before evaluation.
pub enum Acquired<E: Engine> {
    /// Compiled rule snapshot.
    Compiled {
        /// Version number.
        version: u64,
        /// Compiled rule handle.
        rule: Arc<E::Rule>,
        /// Rule metrics handle.
        metrics: Arc<RuleMetrics>,
    },
    /// Old version that must be compiled lazily.
    Lazy {
        /// Version number.
        version: u64,
        /// Expression source bytes.
        expression: Arc<[u8]>,
        /// Rule metrics handle.
        metrics: Arc<RuleMetrics>,
    },
}

impl<E: Engine> Acquired<E> {
    /// Returns the version number.
    pub fn version(&self) -> u64 {
        match self {
            Self::Compiled { version, .. } | Self::Lazy { version, .. } => *version,
        }
    }

    /// Returns the rule metrics handle.
    pub fn metrics(&self) -> Arc<RuleMetrics> {
        match self {
            Self::Compiled { metrics, .. } | Self::Lazy { metrics, .. } => metrics.clone(),
        }
    }
}

/// Shared rule store for one engine implementation.
pub struct Store<E: Engine> {
    data_dir: PathBuf,
    keep: usize,
    max_expr: usize,
    table: RwLock<Arc<RuleTable<E::Rule>>>,
    write_locks: Mutex<HashMap<String, Arc<Mutex<()>>>>,
    cache: Arc<CompiledCache<E::Rule>>,
    logger: Logger,
}

fn recover_mutex<'a, T>(
    result: Result<MutexGuard<'a, T>, std::sync::PoisonError<MutexGuard<'a, T>>>,
) -> MutexGuard<'a, T> {
    match result {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

fn recover_read<'a, T>(
    result: Result<
        std::sync::RwLockReadGuard<'a, T>,
        std::sync::PoisonError<std::sync::RwLockReadGuard<'a, T>>,
    >,
) -> std::sync::RwLockReadGuard<'a, T> {
    match result {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

fn recover_write<'a, T>(
    result: Result<
        std::sync::RwLockWriteGuard<'a, T>,
        std::sync::PoisonError<std::sync::RwLockWriteGuard<'a, T>>,
    >,
) -> std::sync::RwLockWriteGuard<'a, T> {
    match result {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

fn encode_version_file(version: u64, created_at: u64, expression: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(expression.len() + 64);
    out.extend_from_slice(b"{\"version\":");
    out.extend_from_slice(version.to_string().as_bytes());
    out.extend_from_slice(b",\"created_at\":");
    out.extend_from_slice(created_at.to_string().as_bytes());
    out.extend_from_slice(b",\"expression\":");
    jsonata_value::encode_string(&mut out, expression);
    out.push(b'}');
    out
}

struct FileVersion {
    version: u64,
    created_at: u64,
    text: Vec<u8>,
}

fn decode_version_file(data: &[u8]) -> Result<FileVersion, &'static str> {
    let mut vstore = ValueStore::new(0);
    let root = jsonata_value::decode(&mut vstore, data).map_err(|_| "invalid JSON")?;
    if !matches!(root, Val::Obj(_)) {
        return Err("not an object");
    }
    let mut version = None;
    let mut created_at = None;
    let mut expression = None;
    for entry in vstore.obj_entries(root) {
        let key = vstore.bytes(entry.key);
        match key {
            b"version" => match entry.val {
                Val::Int(v) if v > 0 => {
                    version = Some(u64::try_from(v).map_err(|_| "bad version")?);
                }
                _ => return Err("bad version field"),
            },
            b"created_at" => match entry.val {
                Val::Int(v) if v >= 0 => {
                    created_at = Some(u64::try_from(v).map_err(|_| "bad created_at")?);
                }
                _ => return Err("bad created_at field"),
            },
            b"expression" => match entry.val {
                Val::Str(s) => expression = Some(vstore.bytes(s).to_vec()),
                _ => return Err("bad expression field"),
            },
            _ => return Err("unknown field in rule file"),
        }
    }
    Ok(FileVersion {
        version: version.ok_or("missing version")?,
        created_at: created_at.ok_or("missing created_at")?,
        text: expression.ok_or("missing expression")?,
    })
}

fn parse_version_file_name(name: &str) -> Option<u64> {
    let stem = name.strip_suffix(".json")?;
    if stem.is_empty() || !stem.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let number: u64 = stem.parse().ok()?;
    if number == 0 || number.to_string() != stem {
        return None;
    }
    Some(number)
}

impl<E: Engine> Store<E> {
    /// Opens or creates the data directory, loads valid versions, logs and
    /// skips damaged files, and ignores leftover temporary files.
    pub fn open(
        engine: Arc<E>,
        data_dir: &Path,
        keep: usize,
        max_expr: usize,
        logger: Logger,
    ) -> Result<Self, StoreError> {
        let keep = keep.max(1);
        let max_expr = max_expr.max(1);
        fs::create_dir_all(data_dir)?;
        let mut table: RuleTable<E::Rule> = HashMap::new();
        let mut dir_entries: Vec<_> = fs::read_dir(data_dir)?.collect::<Result<Vec<_>, _>>()?;
        dir_entries.sort_by_key(|e| e.file_name());
        for dir_entry in dir_entries {
            let file_type = dir_entry.file_type()?;
            if !file_type.is_dir() {
                continue;
            }
            let Some(dir_name) = dir_entry.file_name().to_str().map(str::to_owned) else {
                logger.warn("skipping rule directory with invalid name", &[]);
                continue;
            };
            let Some(name) = decode_rule_name(&dir_name) else {
                logger.warn("skipping rule directory with invalid name", &[]);
                continue;
            };
            let dir_path = dir_entry.path();
            let mut last = 0u64;
            if let Ok(marker) = fs::read_to_string(dir_path.join("last"))
                && let Ok(n) = marker.trim().parse::<u64>()
                && n > last
            {
                last = n;
            }
            let files = match fs::read_dir(&dir_path) {
                Ok(files) => files,
                Err(_) => {
                    logger.warn(
                        "skipping unreadable rule directory",
                        &[("rule", LogValue::Str(&name))],
                    );
                    continue;
                }
            };
            let mut decoded: Vec<(u64, PathBuf, FileVersion)> = Vec::new();
            for file_entry in files.flatten() {
                let Ok(ft) = file_entry.file_type() else {
                    continue;
                };
                if ft.is_dir() {
                    continue;
                }
                let Some(file_name) = file_entry.file_name().to_str().map(str::to_owned) else {
                    continue;
                };
                if file_name == "last" {
                    continue;
                }
                let Some(number) = parse_version_file_name(&file_name) else {
                    // Leftover temporary files and unknown files are ignored.
                    continue;
                };
                if number > last {
                    last = number;
                }
                let path = file_entry.path();
                let data = match fs::read(&path) {
                    Ok(data) => data,
                    Err(_) => {
                        logger.warn(
                            "skipping unreadable rule version",
                            &[
                                ("rule", LogValue::Str(&name)),
                                ("version", LogValue::UInt(number)),
                            ],
                        );
                        continue;
                    }
                };
                let fv = match decode_version_file(&data) {
                    Ok(fv) => fv,
                    Err(_) => {
                        logger.warn(
                            "skipping broken rule version file",
                            &[
                                ("rule", LogValue::Str(&name)),
                                ("version", LogValue::UInt(number)),
                            ],
                        );
                        continue;
                    }
                };
                if fv.version != number {
                    logger.warn(
                        "skipping rule version with mismatched number",
                        &[
                            ("rule", LogValue::Str(&name)),
                            ("version", LogValue::UInt(number)),
                        ],
                    );
                    continue;
                }
                if fv.text.len() > max_expr {
                    logger.warn(
                        "skipping rule version over expression limit",
                        &[
                            ("rule", LogValue::Str(&name)),
                            ("version", LogValue::UInt(number)),
                        ],
                    );
                    continue;
                }
                decoded.push((number, path, fv));
            }
            decoded.sort_by_key(|a| std::cmp::Reverse(a.0));
            let mut versions: Vec<VersionMeta> = Vec::new();
            let mut latest: Option<Arc<E::Rule>> = None;
            let mut prune_paths: Vec<PathBuf> = Vec::new();
            let mut valid_count = 0usize;
            for (number, path, fv) in decoded {
                let compiled = match engine.compile(&fv.text) {
                    Ok(rule) => rule,
                    Err(_) => {
                        logger.warn(
                            "skipping rule version that does not compile",
                            &[
                                ("rule", LogValue::Str(&name)),
                                ("version", LogValue::UInt(number)),
                            ],
                        );
                        continue;
                    }
                };
                if valid_count == 0 {
                    latest = Some(compiled);
                }
                if valid_count < keep {
                    versions.push(VersionMeta {
                        number,
                        created_at: fv.created_at,
                        text: Arc::from(fv.text),
                    });
                } else {
                    prune_paths.push(path);
                }
                valid_count = valid_count.saturating_add(1);
            }
            versions.sort_by_key(|v| v.number);
            for path in prune_paths {
                let _ = fs::remove_file(&path);
            }
            if versions.is_empty() && last == 0 {
                continue;
            }
            let state = RuleState {
                name: Arc::from(name.as_str()),
                last,
                versions,
                latest,
                metrics: Arc::new(RuleMetrics::new()),
            };
            table.insert(name, Arc::new(state));
        }
        Ok(Self {
            data_dir: data_dir.to_path_buf(),
            keep,
            max_expr,
            table: RwLock::new(Arc::new(table)),
            write_locks: Mutex::new(HashMap::new()),
            cache: Arc::new(CompiledCache::new(DEFAULT_CACHE_CAPACITY)),
            logger,
        })
    }

    /// Returns the shared compiled-rule cache.
    pub fn cache(&self) -> Arc<CompiledCache<E::Rule>> {
        self.cache.clone()
    }

    fn snapshot(&self) -> Arc<RuleTable<E::Rule>> {
        recover_read(self.table.read()).clone()
    }

    fn rule_write_lock(&self, name: &str) -> Arc<Mutex<()>> {
        let mut guard = recover_mutex(self.write_locks.lock());
        guard
            .entry(name.to_string())
            .or_insert_with(|| Arc::new(Mutex::new(())))
            .clone()
    }

    fn rule_dir(&self, name: &str) -> PathBuf {
        self.data_dir.join(encode_rule_name(name))
    }

    fn version_path(&self, name: &str, version: u64) -> PathBuf {
        self.rule_dir(name).join(format!("{version}.json"))
    }

    /// Compiles nothing itself: the caller passes a compiled rule produced on
    /// a worker thread. Same text as the latest version returns its number.
    pub fn put(
        &self,
        name: &str,
        expression: &[u8],
        compiled: Arc<E::Rule>,
    ) -> Result<PutOutcome, StoreError> {
        if !valid_name(name) {
            return Err(StoreError::InvalidName);
        }
        if expression.len() > self.max_expr {
            return Err(StoreError::ExpressionTooLarge);
        }
        let rule_lock = self.rule_write_lock(name);
        let _guard = match rule_lock.lock() {
            Ok(g) => g,
            Err(p) => p.into_inner(),
        };
        self.put_locked(name, expression, compiled)
    }

    fn put_locked(
        &self,
        name: &str,
        expression: &[u8],
        compiled: Arc<E::Rule>,
    ) -> Result<PutOutcome, StoreError> {
        let snapshot = self.snapshot();
        let existing = snapshot.get(name);
        if let Some(state) = existing
            && state.exists()
            && let Some(meta) = state.versions.last()
            && meta.text.as_ref() == expression
        {
            return Ok(PutOutcome {
                version: meta.number,
                metrics: state.metrics.clone(),
            });
        }
        let previous_last = existing.map_or(0, |s| s.last);
        let new_version = previous_last
            .checked_add(1)
            .ok_or(StoreError::VersionOverflow)?;
        let dir = self.rule_dir(name);
        fs::create_dir_all(&dir)?;
        let created_at = now_millis();
        let data = encode_version_file(new_version, created_at, expression);
        let path = dir.join(format!("{new_version}.json"));
        write_file_atomic(&dir, &path, &data)?;

        let new_text: Arc<[u8]> = Arc::from(expression);
        let metrics = if let Some(state) = existing {
            if state.exists() {
                state.metrics.clone()
            } else {
                Arc::new(RuleMetrics::new())
            }
        } else {
            Arc::new(RuleMetrics::new())
        };
        let mut pruned: Vec<u64> = Vec::new();
        {
            let mut table_guard = recover_write(self.table.write());
            let mut next_table = (**table_guard).clone();
            let current = next_table.get(name).cloned().or_else(|| existing.cloned());
            let mut versions = match &current {
                Some(state) if state.exists() => state.versions.clone(),
                _ => Vec::new(),
            };
            versions.push(VersionMeta {
                number: new_version,
                created_at,
                text: new_text,
            });
            while versions.len() > self.keep {
                if let Some(old) = versions.first() {
                    pruned.push(old.number);
                }
                versions.remove(0);
            }
            let state = RuleState {
                name: Arc::from(name),
                last: new_version,
                versions,
                latest: Some(compiled),
                metrics: metrics.clone(),
            };
            next_table.insert(name.to_string(), Arc::new(state));
            *table_guard = Arc::new(next_table);
        }
        for number in pruned {
            let path = self.version_path(name, number);
            if let Err(e) = fs::remove_file(&path)
                && e.kind() != std::io::ErrorKind::NotFound
            {
                self.logger.warn(
                    "failed to prune old rule version",
                    &[
                        ("rule", LogValue::Str(name)),
                        ("version", LogValue::UInt(number)),
                    ],
                );
            }
        }
        Ok(PutOutcome {
            version: new_version,
            metrics,
        })
    }

    /// Fetches one version (`None` or `Some(0)` means latest).
    pub fn get(&self, name: &str, version: Option<u64>) -> Option<RuleVersionInfo> {
        if !valid_name(name) {
            return None;
        }
        let snapshot = self.snapshot();
        let state = snapshot.get(name)?;
        let pos = state.find(version)?;
        let meta = state.versions.get(pos)?;
        Some(RuleVersionInfo {
            name: name.to_string(),
            version: meta.number,
            latest_version: state.versions.last().map_or(meta.number, |m| m.number),
            created_at: meta.created_at,
            expression: meta.text.clone(),
        })
    }

    /// Lists existing rules ordered by name.
    pub fn list(&self) -> Vec<RuleInfo> {
        let snapshot = self.snapshot();
        let mut out: Vec<RuleInfo> = snapshot
            .values()
            .filter(|state| state.exists())
            .filter_map(|state| {
                let last = state.versions.last()?;
                Some(RuleInfo {
                    name: state.name.to_string(),
                    latest_version: last.number,
                    updated_at: last.created_at,
                })
            })
            .collect();
        out.sort_by(|a, b| a.name.cmp(&b.name));
        out
    }

    /// Reports whether a non-deleted rule exists.
    #[cfg(test)]
    pub fn exists(&self, name: &str) -> bool {
        if !valid_name(name) {
            return false;
        }
        let snapshot = self.snapshot();
        snapshot.get(name).is_some_and(|state| state.exists())
    }

    /// Returns the metrics handle of an existing rule.
    pub fn rule_metrics(&self, name: &str) -> Option<Arc<RuleMetrics>> {
        let snapshot = self.snapshot();
        let state = snapshot.get(name)?;
        state.exists().then(|| state.metrics.clone())
    }

    /// Returns `(name, metrics)` for every existing rule.
    pub fn metrics_rules(&self) -> Vec<(String, Arc<RuleMetrics>)> {
        let snapshot = self.snapshot();
        snapshot
            .values()
            .filter(|state| state.exists())
            .map(|state| (state.name.to_string(), state.metrics.clone()))
            .collect()
    }

    /// Acquires a compiled snapshot for evaluation (`None`/`Some(0)` latest).
    pub fn acquire(&self, name: &str, version: Option<u64>) -> Option<Acquired<E>> {
        if !valid_name(name) {
            return None;
        }
        let snapshot = self.snapshot();
        let state = snapshot.get(name)?;
        let pos = state.find(version)?;
        let meta = state.versions.get(pos)?;
        let latest_pos = state.versions.len().checked_sub(1);
        if Some(pos) == latest_pos
            && let Some(rule) = &state.latest
        {
            return Some(Acquired::Compiled {
                version: meta.number,
                rule: rule.clone(),
                metrics: state.metrics.clone(),
            });
        }
        if let Some(rule) = self.cache.get(name, meta.number) {
            return Some(Acquired::Compiled {
                version: meta.number,
                rule,
                metrics: state.metrics.clone(),
            });
        }
        Some(Acquired::Lazy {
            version: meta.number,
            expression: meta.text.clone(),
            metrics: state.metrics.clone(),
        })
    }

    /// Deletes a rule's version files while keeping its `last` marker.
    pub fn delete(&self, name: &str) -> Result<Option<DeleteOutcome>, StoreError> {
        if !valid_name(name) {
            return Err(StoreError::InvalidName);
        }
        let rule_lock = self.rule_write_lock(name);
        let _guard = match rule_lock.lock() {
            Ok(g) => g,
            Err(p) => p.into_inner(),
        };
        let snapshot = self.snapshot();
        let Some(state) = snapshot.get(name) else {
            return Ok(None);
        };
        if !state.exists() {
            return Ok(None);
        }
        let last = state.last;
        let old_metrics = state.metrics.clone();
        let deleted_version = state.versions.last().map_or(0, |m| m.number);
        let dir = self.rule_dir(name);
        fs::create_dir_all(&dir)?;
        let marker = last.to_string();
        write_file_atomic(&dir, &dir.join("last"), marker.as_bytes())?;
        if let Ok(entries) = fs::read_dir(&dir) {
            for entry in entries.flatten() {
                let Ok(ft) = entry.file_type() else {
                    continue;
                };
                if ft.is_dir() {
                    continue;
                }
                let file_name = entry.file_name();
                if file_name == "last" {
                    continue;
                }
                if entry.path().is_file()
                    && let Err(e) = fs::remove_file(entry.path())
                    && e.kind() != std::io::ErrorKind::NotFound
                {
                    self.logger.warn(
                        "failed to remove rule file during delete",
                        &[("rule", LogValue::Str(name))],
                    );
                }
            }
        }
        let _ = sync_dir(&dir);
        {
            let mut table_guard = recover_write(self.table.write());
            let mut next_table = (**table_guard).clone();
            let tombstone = RuleState {
                name: Arc::from(name),
                last,
                versions: Vec::new(),
                latest: None,
                metrics: Arc::new(RuleMetrics::new()),
            };
            next_table.insert(name.to_string(), Arc::new(tombstone));
            *table_guard = Arc::new(next_table);
        }
        self.cache.remove_rule(name);
        Ok(Some(DeleteOutcome {
            metrics: old_metrics,
            version: deleted_version,
        }))
    }
}

#[cfg(test)]
#[path = "store_tests.rs"]
mod tests;
