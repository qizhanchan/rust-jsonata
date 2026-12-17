#![forbid(unsafe_code)]
//! JSONata evaluator, built-in functions, and public API.
//!
//! ```
//! use jsonata::{Options, Session, compile};
//!
//! let expr = compile(b"a + 1").expect("compile");
//! let mut session = Session::new();
//! let out = expr
//!     .eval_json(&mut session, br#"{"a":1}"#, &Options::default())
//!     .expect("evaluate");
//! assert_eq!(out, Some(&b"2"[..]));
//! ```

mod bignum;
mod builtins;
mod calls;
mod compile;
mod decimal_parse;
mod err;
mod eval;
mod format_cache;
mod functions;
mod globals;
mod group;
mod interp;
mod map;
mod operators;
mod path;
mod predicates;
mod profile;
mod signature;
mod sort;
mod state;
mod stringify;
mod tables;
mod transform;
mod tuples;
mod u64map;
mod util;
mod value_ops;

use std::sync::Arc;

pub use err::{Error, ErrorCode, ErrorPhase, ErrorValue, write_error_value};
pub use globals::Globals;
pub use profile::Profile;

use compile::Compiled;
use err::Fault;
use interp::Interp;
use state::{NO_FRAME, Pools, State};

/// An external variable binding supplied to an evaluation.
#[derive(Clone, Copy, Debug)]
pub struct Binding<'a> {
    /// Variable name without the leading `$`.
    pub name: &'a [u8],
    /// The binding's value encoded as JSON.
    pub json: &'a [u8],
}

/// Options controlling one evaluation. Zero values select defaults.
#[derive(Clone, Copy)]
pub struct Options<'a> {
    /// Maximum evaluation depth (0 selects 1000; values above the internal
    /// cap of 10,000 are clamped to 10,000).
    pub max_depth: usize,
    /// Wall-clock limit in milliseconds (0 disables the limit).
    pub time_limit_ms: u64,
    /// Memory limit in bytes for this evaluation (0 selects 1 GiB).
    pub memory_limit: usize,
    /// Fixed clock in milliseconds since the Unix epoch; `None` uses the
    /// system clock.
    pub now_ms: Option<i64>,
    /// External variable bindings (names without `$`, values as JSON bytes).
    pub bindings: &'a [Binding<'a>],
    /// Extension profile (standard or decimal).
    pub profile: Profile,
    /// Shared read-only global lookup tables.
    pub globals: Option<&'a Globals>,
}

impl Default for Options<'_> {
    fn default() -> Self {
        Options {
            max_depth: 0,
            time_limit_ms: 0,
            memory_limit: 0,
            now_ms: None,
            bindings: &[],
            profile: Profile::Standard,
            globals: None,
        }
    }
}

/// A compiled JSONata expression. Cheap to clone and safe to share across
/// threads.
#[derive(Clone)]
pub struct Expr {
    inner: Arc<Compiled>,
}

impl std::fmt::Debug for Expr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Expr")
    }
}

const MAX_EFFECTIVE_DEPTH: usize = 10_000;

/// Parses and compiles a JSONata expression.
pub fn compile(src: &[u8]) -> Result<Expr, Error> {
    let program = jsonata_parser::parse(src).map_err(|err| Error::from_parser(err).finalize())?;
    let compiled = Compiled::new(program, 0).map_err(|err| err.finalize().into_inner())?;
    Ok(Expr {
        inner: Arc::new(compiled),
    })
}

/// Mutable per-thread evaluation state, reusable across any number of
/// expressions and inputs.
pub struct Session {
    store: jsonata_value::Store,
    state: State,
    pools: Pools,
    out: Vec<u8>,
    retained_limit: usize,
    frozen_input: bool,
}

impl Default for Session {
    fn default() -> Self {
        Session::new()
    }
}

impl Session {
    /// Creates an empty session.
    pub fn new() -> Self {
        Session {
            store: jsonata_value::Store::new(0),
            state: State::new(),
            pools: Pools::new(),
            out: Vec::new(),
            retained_limit: 16 * 1024 * 1024,
            frozen_input: false,
        }
    }

    /// Test hook: decode each input JSON document into a fresh frozen base
    /// store instead of the session's local store.
    pub fn set_frozen_input(&mut self, on: bool) {
        self.frozen_input = on;
    }

    /// Sets the maximum retained capacity in bytes kept between evaluations.
    /// Buffers above the threshold are released after every evaluation.
    pub fn set_retained_bytes(&mut self, bytes: usize) {
        self.retained_limit = bytes;
    }

    /// Returns the configured retained-capacity threshold.
    pub fn retained_limit(&self) -> usize {
        self.retained_limit
    }

    /// Enables the store's poison mode, which overwrites rolled-back storage
    /// with recognizable garbage before truncating (for tests).
    pub fn set_poison(&mut self, on: bool) {
        self.store.set_poison(on);
    }

    /// Total bytes of capacity currently retained by the session.
    pub fn retained_bytes(&self) -> usize {
        self.store.retained_bytes()
            + self.state.retained_bytes()
            + self.pools.retained_bytes()
            + self.out.capacity()
    }

    /// Releases retained buffers above the configured threshold.
    pub fn shrink(&mut self) {
        let limit = self.retained_limit;
        if self.out.capacity() > limit {
            self.out.shrink_to_fit();
        }
        self.store.shrink(limit);
        self.state.shrink(limit);
        self.pools.shrink(limit);
        self.state.regex_scratch.shrink(limit / 4);
    }

    fn finish_eval(&mut self) {
        self.store.reset();
        self.state.clear_after_eval();
        self.shrink();
    }
}

impl Expr {
    /// Evaluates the expression against raw JSON `input`.
    ///
    /// Empty `input` means undefined. `Ok(None)` means the result is
    /// undefined or a function; otherwise the returned bytes borrow the
    /// session's output buffer.
    pub fn eval_json<'a>(
        &self,
        session: &'a mut Session,
        input: &[u8],
        opts: &Options<'_>,
    ) -> Result<Option<&'a [u8]>, Error> {
        let result = self.eval_json_inner(session, input, opts);
        session.finish_eval();
        match result {
            Ok(()) => Ok(if session.out.is_empty() {
                None
            } else {
                Some(&session.out[..])
            }),
            Err(err) => Err(err.finalize().into_inner()),
        }
    }

    fn eval_json_inner(
        &self,
        session: &mut Session,
        input: &[u8],
        opts: &Options<'_>,
    ) -> Result<(), Fault> {
        session.out.clear();
        if session.out.capacity() > session.retained_limit {
            session.out = Vec::new();
        }
        session.store.reset();
        let limit = if opts.memory_limit == 0 {
            jsonata_value::DEFAULT_LIMIT
        } else {
            opts.memory_limit
        };
        let max_depth = if opts.max_depth == 0 {
            1000
        } else {
            opts.max_depth.min(MAX_EFFECTIVE_DEPTH)
        };
        let now = match opts.now_ms {
            Some(n) => n,
            None => Interp::now_millis(),
        };
        session
            .state
            .reset_for_eval(max_depth, opts.time_limit_ms, now, opts.profile);

        let root = &self.inner;
        let requested_globals = opts.globals.filter(|g| g.any_ref(&root.global_refs));
        let mut effective_globals: Option<Globals> = None;
        let input_val;
        if session.frozen_input {
            let mut tmp = jsonata_value::Store::new(limit);
            let temp_input = if input.is_empty() {
                jsonata_value::Val::Undef
            } else {
                jsonata_value::decode(&mut tmp, input)
                    .map_err(|err| Fault::from_value(err).finalize())?
            };
            let mut names: Vec<Vec<u8>> = Vec::new();
            let mut roots: Vec<jsonata_value::Val> = Vec::new();
            if let Some(g) = requested_globals {
                tmp.set_limit(jsonata_value::MAX_LIMIT)
                    .map_err(Fault::from_value)?;
                let src = jsonata_value::Store::with_base(
                    jsonata_value::DEFAULT_LIMIT,
                    Arc::clone(g.frozen()),
                );
                for name in &root.global_refs {
                    if let Some(root_val) = g.get(name) {
                        let copied = globals::copy_value(&src, &mut tmp, root_val)?;
                        names.push(name.clone());
                        roots.push(copied);
                    }
                }
            }
            let input_slot = if temp_input == jsonata_value::Val::Undef {
                None
            } else {
                let slot = roots.len();
                roots.push(temp_input);
                Some(slot)
            };
            let mut frozen_roots = roots;
            let frozen = tmp.freeze(&mut frozen_roots).map_err(Fault::from_value)?;
            let frozen = Arc::new(frozen);
            input_val = input_slot
                .and_then(|slot| frozen_roots.get(slot).copied())
                .unwrap_or(jsonata_value::Val::Undef);
            let table_count = names.len();
            let table_roots: Vec<jsonata_value::Val> =
                frozen_roots.into_iter().take(table_count).collect();
            let effective = Globals::from_frozen(Arc::clone(&frozen), names, table_roots);
            session.store.set_limit(limit).map_err(Fault::from_value)?;
            session.store.set_base(Some(Arc::clone(effective.frozen())));
            effective_globals = Some(effective);
        } else {
            session.store.set_limit(limit).map_err(Fault::from_value)?;
            if let Some(g) = requested_globals {
                let same = session
                    .store
                    .base()
                    .is_some_and(|base| Arc::ptr_eq(base, g.frozen()));
                if !same {
                    session.store.set_base(Some(Arc::clone(g.frozen())));
                }
            }
            // Decode input first (input errors have phase Input).
            input_val = if input.is_empty() {
                jsonata_value::Val::Undef
            } else {
                jsonata_value::decode(&mut session.store, input)
                    .map_err(|err| Fault::from_value(err).finalize())?
            };
        }

        // Decode external bindings into the session's local store, using the
        // reusable value vector.
        session.state.binding_vals.clear();
        for binding in opts.bindings {
            let value = jsonata_value::decode(&mut session.store, binding.json)
                .map_err(|err| Fault::from_value(err).finalize())?;
            session.state.binding_vals.push(value);
        }
        let active_globals = effective_globals.as_ref().or(requested_globals);

        // Construct the interpreter borrowing the session fields directly.
        let mut out_buf = std::mem::take(&mut session.out);
        let eval_result = {
            let mut it = Interp::new(
                &mut session.store,
                &mut session.state,
                &session.pools,
                root,
                &mut out_buf,
            );
            it.init_symbols(root)
                .and_then(|_| it.preload_literals(root))
                .and_then(|_| it.init_environment(input_val, opts.bindings, active_globals))
                .and_then(|(root_input, exec_env)| {
                    let root_node = root.program.root();
                    it.evaluate(root, root_node, root_input, exec_env)
                })
        };
        session.out = out_buf;
        let value = eval_result.map_err(Fault::finalize)?;
        if value == jsonata_value::Val::Undef {
            return Ok(());
        }
        if matches!(value, jsonata_value::Val::Func(_)) {
            let is_moment = {
                let it = Interp::new(
                    &mut session.store,
                    &mut session.state,
                    &session.pools,
                    root,
                    &mut session.out,
                );
                it.moment_of(value).is_some()
            };
            if !is_moment {
                return Ok(());
            }
        }
        session.out.clear();
        let encode_result = {
            let mut it = Interp::new(
                &mut session.store,
                &mut session.state,
                &session.pools,
                root,
                &mut session.out,
            );
            it.encode_result(value)
        };
        encode_result.map_err(Fault::finalize)
    }
}

impl Interp<'_> {
    /// Sets up root symbols, environment frames, external bindings, `$` and
    /// the outer wrapper for array inputs.
    fn init_environment(
        &mut self,
        input: jsonata_value::Val,
        bindings: &[Binding<'_>],
        globals: Option<&Globals>,
    ) -> Result<(jsonata_value::Val, u32), Fault> {
        let static_env = self.new_frame(NO_FRAME);
        let env = self.new_frame(static_env);
        let exec_env = self.new_frame(env);
        self.state.exec_env = exec_env;
        if let Some(globals) = globals {
            let root = self.root;
            for name in &root.global_refs {
                if let Some(value) = globals.get(name) {
                    let sym = self.intern_name(name);
                    self.bind_sym(exec_env, sym, value);
                }
            }
        }
        for (i, binding) in bindings.iter().enumerate() {
            let value = self
                .state
                .binding_vals
                .get(i)
                .copied()
                .unwrap_or(jsonata_value::Val::Undef);
            let sym = self.intern_name(binding.name);
            self.bind_sym(exec_env, sym, value);
        }
        let dollar = self.intern_name(b"$");
        self.bind_sym(exec_env, dollar, input);
        let root_input = if matches!(input, jsonata_value::Val::Arr(_)) {
            let one = [input];
            self.put_arr(
                &one,
                jsonata_value::ArrFlags::SEQUENCE | jsonata_value::ArrFlags::OUTER_WRAPPER,
            )?
        } else {
            input
        };
        Ok((root_input, exec_env))
    }
}

const _: fn() = || {
    fn assert_send_sync<T: Send + Sync>() {}
    fn assert_send_sync_expr<T: Send + Sync>() {}
    assert_send_sync::<Expr>();
    assert_send_sync_expr::<Expr>();
};
