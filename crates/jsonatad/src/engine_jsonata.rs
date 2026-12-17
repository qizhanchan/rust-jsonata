//! Adapter connecting the HTTP service to the real `jsonata` evaluator.

use std::marker::PhantomData;
use std::sync::Arc;

use jsonata::{Binding, Error, ErrorPhase as JPhase, ErrorValue, Options, Profile as JProfile};
use serde::Deserialize;
use serde::de::{MapAccess, Visitor};
use serde_json::value::RawValue;

use crate::config::{Config, Profile};
use crate::engine::{Engine, EngineError, ErrorPhase, Limits};

/// Real engine backed by the `jsonata` crate.
pub struct JsonataEngine {
    profile: JProfile,
    session_retain: usize,
    globals: Option<jsonata::Globals>,
}

impl JsonataEngine {
    /// Builds the real engine adapter from the service configuration.
    pub fn connect(config: &Config) -> Result<Self, String> {
        let profile = match config.profile {
            Profile::Standard => JProfile::Standard,
            Profile::Decimal => JProfile::Decimal,
        };
        let globals = match config.bindings_dir() {
            Some(dir) => Some(
                jsonata::Globals::load_dir(dir)
                    .map_err(|err| format!("invalid --bindings: {}", err.message()))?,
            ),
            None => None,
        };
        Ok(Self {
            profile,
            session_retain: config.session_retain,
            globals,
        })
    }
}

/// Constructs the real engine used by the binary.
pub fn connect(config: &Config) -> Result<JsonataEngine, String> {
    JsonataEngine::connect(config)
}

struct RawBindings<'a> {
    pairs: Vec<(String, &'a RawValue)>,
}

impl<'de> Deserialize<'de> for RawBindings<'de> {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct BindingsVisitor<'a>(PhantomData<&'a ()>);
        impl<'de> Visitor<'de> for BindingsVisitor<'de> {
            type Value = RawBindings<'de>;

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a JSON object of variable bindings")
            }

            fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
            where
                A: MapAccess<'de>,
            {
                let mut pairs = Vec::new();
                while let Some(entry) = map.next_entry::<String, &'de RawValue>()? {
                    pairs.push(entry);
                }
                Ok(RawBindings { pairs })
            }
        }
        deserializer.deserialize_map(BindingsVisitor(PhantomData))
    }
}

fn parse_bindings(raw: &[u8]) -> Result<Vec<(String, &RawValue)>, EngineError> {
    serde_json::from_slice::<RawBindings<'_>>(raw)
        .map(|bindings| bindings.pairs)
        .map_err(|_| EngineError {
            code: "D2001".into(),
            message: "Invalid JSON".into(),
            position: None,
            token: None,
            phase: ErrorPhase::Input,
        })
}

fn error_value_text(value: &ErrorValue) -> String {
    match value {
        ErrorValue::Null => "null".into(),
        ErrorValue::Bool(b) => b.to_string(),
        ErrorValue::Number(n) => {
            let store = jsonata_value::Store::new(0);
            let mut out = Vec::new();
            jsonata_value::append_number(&store, jsonata_value::from_f64(*n), &mut out);
            String::from_utf8_lossy(&out).into_owned()
        }
        ErrorValue::String(bytes) | ErrorValue::Json(bytes) => {
            String::from_utf8_lossy(bytes).into_owned()
        }
        ErrorValue::Regex => "{}".into(),
    }
}

fn map_phase(phase: JPhase) -> ErrorPhase {
    match phase {
        JPhase::Compile => ErrorPhase::Compile,
        JPhase::Input => ErrorPhase::Input,
        JPhase::Evaluate => ErrorPhase::Evaluate,
    }
}

fn map_error(err: Error) -> EngineError {
    EngineError {
        code: err.code.as_str().to_string(),
        message: err.message(),
        position: err.position.map(i64::from),
        token: err.token.as_ref().map(error_value_text),
        phase: map_phase(err.phase()),
    }
}

impl Engine for JsonataEngine {
    type Rule = jsonata::Expr;
    type Session = jsonata::Session;

    fn compile(&self, expression: &[u8]) -> Result<Arc<Self::Rule>, EngineError> {
        jsonata::compile(expression)
            .map(Arc::new)
            .map_err(map_error)
    }

    fn new_session(&self) -> Self::Session {
        let mut session = jsonata::Session::new();
        session.set_retained_bytes(self.session_retain);
        session
    }

    fn evaluate<'a>(
        &self,
        session: &'a mut Self::Session,
        rule: &Self::Rule,
        input: &[u8],
        bindings: Option<&[u8]>,
        limits: Limits,
    ) -> Result<Option<&'a [u8]>, EngineError> {
        let parsed = match bindings {
            Some(raw) => parse_bindings(raw)?,
            None => Vec::new(),
        };
        let binding_list: Vec<Binding<'_>> = parsed
            .iter()
            .map(|(name, raw)| Binding {
                name: name.as_bytes(),
                json: raw.get().as_bytes(),
            })
            .collect();
        let time_limit_ms = u64::try_from(limits.time.as_millis())
            .unwrap_or(u64::MAX)
            .max(1);
        let opts = Options {
            time_limit_ms,
            memory_limit: limits.memory,
            profile: self.profile,
            bindings: &binding_list,
            globals: self.globals.as_ref(),
            ..Options::default()
        };
        rule.eval_json(session, input, &opts).map_err(map_error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bindings_keep_order_duplicates_and_exact_numbers() {
        let raw = br#"{"x":1,"bad-name":2,"x":9007199254740993,"s":"a\u0062"}"#;
        let pairs = parse_bindings(raw).unwrap();
        assert_eq!(pairs.len(), 4);
        assert_eq!(pairs[0].0, "x");
        assert_eq!(pairs[0].1.get(), "1");
        assert_eq!(pairs[1].0, "bad-name");
        assert_eq!(pairs[1].1.get(), "2");
        assert_eq!(pairs[2].0, "x");
        assert_eq!(pairs[2].1.get(), "9007199254740993");
        assert_eq!(pairs[3].0, "s");
        assert_eq!(pairs[3].1.get(), "\"a\\u0062\"");
    }

    #[test]
    fn maps_error_fields() {
        let err = jsonata::compile(b"1 +").unwrap_err();
        let mapped = map_error(err);
        assert_eq!(mapped.code, "S0207");
        assert_eq!(mapped.position, Some(3));
        assert_eq!(mapped.token.as_deref(), Some("(end)"));
        assert_eq!(mapped.phase, ErrorPhase::Compile);
        assert!(!mapped.message.is_empty());

        let rule = jsonata::compile(b"\"s\" - 1").unwrap();
        let engine = JsonataEngine {
            profile: JProfile::Standard,
            session_retain: 16 * 1024 * 1024,
            globals: None,
        };
        let mut session = engine.new_session();
        let mapped = engine
            .evaluate(
                &mut session,
                &rule,
                b"{}",
                None,
                Limits {
                    time: std::time::Duration::from_secs(1),
                    memory: 64 << 20,
                },
            )
            .unwrap_err();
        assert_eq!(mapped.code, "T2001");
        assert_eq!(mapped.position, Some(5));
        assert_eq!(mapped.token.as_deref(), Some("-"));
        assert_eq!(mapped.phase, ErrorPhase::Evaluate);
    }

    #[test]
    fn input_error_has_input_phase_and_bindings_work() {
        let engine = JsonataEngine {
            profile: JProfile::Standard,
            session_retain: 16 * 1024 * 1024,
            globals: None,
        };
        let rule = jsonata::compile(b"a").unwrap();
        let mut session = engine.new_session();
        let limits = Limits {
            time: std::time::Duration::from_secs(1),
            memory: 64 << 20,
        };
        let err = match engine.evaluate(&mut session, &rule, b"{bad", None, limits) {
            Ok(_) => panic!("expected input error"),
            Err(err) => err,
        };
        assert_eq!(err.phase, ErrorPhase::Input);
        assert_eq!(err.code, "D2001");

        let rule = jsonata::compile(b"$x + a").unwrap();
        let out = engine
            .evaluate(
                &mut session,
                &rule,
                br#"{"a":9007199254740993}"#,
                Some(br#"{"x":1,"x":2}"#),
                limits,
            )
            .unwrap();
        assert_eq!(out, Some(&b"9007199254740995"[..]));
    }
}
