//! Function signature parser and type matching data.
//!
//! A signature such as `<s-n?:s>` is parsed once into a list of [`Param`]
//! values. Each parameter carries a bitmask of accepted argument type symbols,
//! quantifier bounds, lazy/greedy mode, context (`-`) information, and an
//! optional array/function subtype. Matching never uses a regular expression.

use std::fmt;

use jsonata_value::Val;

/// Argument type symbols used by signature matching.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ArgType {
    /// Array (`a`).
    Array,
    /// Boolean (`b`).
    Bool,
    /// Function (`f`).
    Function,
    /// Null (`l`).
    Null,
    /// Number (`n`).
    Number,
    /// Object (`o`).
    Object,
    /// String (`s`).
    String,
    /// Missing / undefined (`m`).
    Missing,
}

impl ArgType {
    /// Returns the single-letter signature symbol.
    pub const fn code(self) -> u8 {
        match self {
            ArgType::Array => b'a',
            ArgType::Bool => b'b',
            ArgType::Function => b'f',
            ArgType::Null => b'l',
            ArgType::Missing => b'm',
            ArgType::Number => b'n',
            ArgType::Object => b'o',
            ArgType::String => b's',
        }
    }

    /// Classifies a JSONata value the same way signature.js `getSymbol` does.
    pub fn of(v: Val) -> Self {
        match v {
            Val::Undef => ArgType::Missing,
            Val::Null => ArgType::Null,
            Val::Bool(_) => ArgType::Bool,
            Val::Int(_) | Val::Num(_) | Val::Big(_) => ArgType::Number,
            Val::Str(_) => ArgType::String,
            Val::Arr(_) => ArgType::Array,
            Val::Obj(_) => ArgType::Object,
            Val::Func(_) => ArgType::Function,
        }
    }
}

pub(crate) fn symbol_bit(code: u8) -> u32 {
    if code.is_ascii_lowercase() {
        1u32 << u32::from(code.saturating_sub(b'a'))
    } else {
        0
    }
}

fn mask_from_bytes(symbols: &[u8]) -> TypeMask {
    let mut bits = 0u32;
    for &c in symbols {
        bits |= symbol_bit(c);
    }
    TypeMask(bits)
}

/// A set of accepted argument type symbols.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct TypeMask(u32);

impl TypeMask {
    /// No type symbols.
    pub const EMPTY: TypeMask = TypeMask(0);

    /// Creates a mask from raw bits (bit `c - b'a'` for symbol `c`).
    pub const fn from_bits(bits: u32) -> Self {
        TypeMask(bits)
    }

    /// Returns the raw bits.
    pub const fn bits(self) -> u32 {
        self.0
    }

    /// Reports whether the mask contains `ty`.
    pub fn contains(self, ty: ArgType) -> bool {
        self.0 & symbol_bit(ty.code()) != 0
    }

    /// Reports whether the mask is empty.
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }
}

/// The declared base type of one signature parameter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParamKind {
    /// String parameter (`s`).
    String,
    /// Number parameter (`n`).
    Number,
    /// Boolean parameter (`b`).
    Boolean,
    /// Null parameter (`l`).
    Null,
    /// Object parameter (`o`).
    Object,
    /// Array parameter (`a`).
    Array,
    /// Function parameter (`f`).
    Function,
    /// Any JSON value parameter (`j`).
    Json,
    /// Any value parameter (`x`).
    Any,
    /// Union choice parameter (`(...)`).
    Choice,
}

/// One parsed signature parameter (an "atom" in signature.js).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Param {
    /// Declared base type.
    pub kind: ParamKind,
    /// Argument type symbols accepted by this parameter.
    pub accepts: TypeMask,
    /// Minimum number of arguments matched (0 for optional, otherwise 1).
    pub min: u8,
    /// Whether the parameter accepts one or more arguments (`+`).
    pub many: bool,
    /// Whether greedy matching is made lazy (`??`, `+?`).
    pub lazy: bool,
    /// Whether a missing argument may be supplied from the evaluation context (`-`).
    pub context: bool,
    /// Types accepted from the context value when `context` is set and the
    /// argument is missing.
    pub context_accepts: TypeMask,
    /// Whether the context regex accepts every type because it can match the
    /// empty string (for example when `-` follows `?`).
    pub context_always: bool,
    /// Content type preceding a nested `<...>` on an array or function.
    pub subtype: Option<Box<[u8]>>,
}

impl Param {
    /// Reports whether this parameter explicitly expects an array (`a`).
    pub fn is_array(self: &Param) -> bool {
        self.kind == ParamKind::Array
    }
}

/// A parsed function signature definition.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Signature {
    pub(crate) definition: Box<[u8]>,
    pub(crate) params: Vec<Param>,
}

/// Stable signature parse error code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SignatureErrorCode {
    /// Type parameter applied to an unsupported signature type (`S0401`).
    S0401,
    /// Parameterized type inside a signature choice (`S0402`).
    S0402,
}

impl SignatureErrorCode {
    /// Returns the code string.
    pub const fn as_str(self) -> &'static str {
        match self {
            SignatureErrorCode::S0401 => "S0401",
            SignatureErrorCode::S0402 => "S0402",
        }
    }
}

/// An error raised while parsing a signature definition.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignatureError {
    /// Error code (`S0401` or `S0402`).
    pub code: SignatureErrorCode,
    /// UTF-16 code unit offset within the signature string.
    pub offset: usize,
    /// Offending type or choice text, when applicable.
    pub value: Option<Vec<u8>>,
}

/// A range of argument positions matched by one parameter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ArgMatch {
    /// First argument index.
    pub start: usize,
    /// Number of arguments matched.
    pub len: usize,
}

impl ArgMatch {
    /// Returns whether no argument was matched.
    pub const fn is_empty(self) -> bool {
        self.len == 0
    }
}

/// Validation error codes produced by signature checking.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ValidationCode {
    /// Argument type does not match the signature (`T0410`).
    T0410,
    /// Context value type does not match a `-` parameter (`T0411`).
    T0411,
    /// Typed array contains an element of the wrong type (`T0412`).
    T0412,
}

impl ValidationCode {
    /// Returns the code string.
    pub const fn as_str(self) -> &'static str {
        match self {
            ValidationCode::T0410 => "T0410",
            ValidationCode::T0411 => "T0411",
            ValidationCode::T0412 => "T0412",
        }
    }
}

/// An error found while validating concrete arguments against a signature.
#[derive(Clone, Debug, PartialEq)]
pub struct ValidationError {
    /// `T0410` (wrong type), `T0411` (wrong context type), or `T0412` (bad
    /// typed array element).
    pub code: ValidationCode,
    /// One-based argument index reported by the reference implementation.
    pub index: usize,
    /// Offending value, when available.
    pub value: Option<Val>,
    /// Expected plural type name for `T0412`.
    pub expected_type: Option<&'static str>,
    /// Subtype text for `T0412`.
    pub subtype: Option<Box<[u8]>>,
}

/// Action needed to build one validated argument from the raw argument list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ValidatedArg {
    /// Use `args[index]` unchanged.
    Pass(usize),
    /// Use `args[index]` wrapped as a single-element array.
    WrapArray(usize),
    /// The argument is missing (undefined).
    Undefined,
    /// Substitute the evaluation context.
    Context,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PrevRef {
    Current,
    Index(usize),
}

#[derive(Clone, Debug)]
struct ParamBuilder {
    kind: Option<ParamKind>,
    type_label: Vec<u8>,
    base_mask: TypeMask,
    quant: Vec<u8>,
    context: bool,
    context_accepts: TypeMask,
    context_always: bool,
    subtype: Option<Box<[u8]>>,
}

impl ParamBuilder {
    fn new() -> Self {
        ParamBuilder {
            kind: None,
            type_label: Vec::new(),
            base_mask: TypeMask::EMPTY,
            quant: Vec::new(),
            context: false,
            context_accepts: TypeMask::EMPTY,
            context_always: false,
            subtype: None,
        }
    }
}

fn set_base(param: &mut ParamBuilder, kind: ParamKind, label: &[u8], mask: TypeMask) {
    param.kind = Some(kind);
    param.type_label.clear();
    param.type_label.extend_from_slice(label);
    param.base_mask = mask;
}

fn find_closing(units: &[u16], start: usize, open: u16, close: u16) -> usize {
    let mut depth = 1i64;
    let mut pos = start;
    while pos < units.len() {
        pos += 1;
        match units.get(pos).copied() {
            Some(sym) if sym == close => {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            Some(sym) if sym == open => depth += 1,
            _ => {}
        }
    }
    pos
}

fn with_prev<R>(
    params: &mut [ParamBuilder],
    param: &mut ParamBuilder,
    prev: PrevRef,
    f: impl FnOnce(&mut ParamBuilder) -> R,
) -> R {
    match prev {
        PrevRef::Current => f(param),
        PrevRef::Index(i) => match params.get_mut(i) {
            Some(p) => f(p),
            None => f(param),
        },
    }
}

/// Parses a signature definition such as `"<s-n?:s>"`.
///
/// The definition is expected to start with `<`; characters from `:` onward
/// are ignored, matching the reference parser.
pub fn parse_signature(definition: &[u8]) -> Result<Signature, SignatureError> {
    let units = crate::text::source_to_units(definition);
    let mut params: Vec<ParamBuilder> = Vec::new();
    let mut param = ParamBuilder::new();
    let mut prev = PrevRef::Current;
    let mut position = 1usize;

    while position < units.len() {
        let symbol = units.get(position).copied().unwrap_or(0);
        if symbol == u16::from(b':') {
            break;
        }
        match symbol {
            c if c == u16::from(b's')
                || c == u16::from(b'n')
                || c == u16::from(b'b')
                || c == u16::from(b'l')
                || c == u16::from(b'o') =>
            {
                let ch = c as u8;
                let (kind, label) = match ch {
                    b's' => (ParamKind::String, b"s".as_slice()),
                    b'n' => (ParamKind::Number, b"n".as_slice()),
                    b'b' => (ParamKind::Boolean, b"b".as_slice()),
                    b'l' => (ParamKind::Null, b"l".as_slice()),
                    _ => (ParamKind::Object, b"o".as_slice()),
                };
                let mask_bytes = [ch, b'm'];
                set_base(&mut param, kind, label, mask_from_bytes(&mask_bytes));
                params.push(std::mem::replace(&mut param, ParamBuilder::new()));
                prev = PrevRef::Index(params.len().saturating_sub(1));
            }
            c if c == u16::from(b'a') => {
                set_base(
                    &mut param,
                    ParamKind::Array,
                    b"a",
                    mask_from_bytes(b"asnblfom"),
                );
                params.push(std::mem::replace(&mut param, ParamBuilder::new()));
                prev = PrevRef::Index(params.len().saturating_sub(1));
            }
            c if c == u16::from(b'f') => {
                set_base(&mut param, ParamKind::Function, b"f", mask_from_bytes(b"f"));
                params.push(std::mem::replace(&mut param, ParamBuilder::new()));
                prev = PrevRef::Index(params.len().saturating_sub(1));
            }
            c if c == u16::from(b'j') => {
                set_base(
                    &mut param,
                    ParamKind::Json,
                    b"j",
                    mask_from_bytes(b"asnblom"),
                );
                params.push(std::mem::replace(&mut param, ParamBuilder::new()));
                prev = PrevRef::Index(params.len().saturating_sub(1));
            }
            c if c == u16::from(b'x') => {
                set_base(
                    &mut param,
                    ParamKind::Any,
                    b"x",
                    mask_from_bytes(b"asnblfom"),
                );
                params.push(std::mem::replace(&mut param, ParamBuilder::new()));
                prev = PrevRef::Index(params.len().saturating_sub(1));
            }
            c if c == u16::from(b'-') => {
                with_prev(&mut params, &mut param, prev, |p| {
                    p.context = true;
                    p.context_accepts = p.base_mask;
                    p.context_always = matches!(p.quant.first().copied(), Some(b'?' | b'*'));
                    p.quant.push(b'?');
                });
            }
            c if c == u16::from(b'?') || c == u16::from(b'+') => {
                let ch = c as u8;
                with_prev(&mut params, &mut param, prev, |p| p.quant.push(ch));
            }
            c if c == u16::from(b'(') => {
                let end = find_closing(&units, position, u16::from(b'('), u16::from(b')'));
                let choice_units = units
                    .get(position.saturating_add(1)..end.min(units.len()))
                    .unwrap_or(&[]);
                if choice_units.contains(&u16::from(b'<')) {
                    return Err(SignatureError {
                        code: SignatureErrorCode::S0402,
                        offset: position,
                        value: Some(crate::text::units_slice_wtf8(
                            &units,
                            position.saturating_add(1),
                            end,
                        )),
                    });
                }
                let mut choice_bytes = Vec::new();
                crate::text::push_units_wtf8(choice_units, &mut choice_bytes);
                let mut mask_bytes = choice_bytes.clone();
                mask_bytes.push(b'm');
                let mut label = Vec::with_capacity(choice_bytes.len().saturating_add(2));
                label.push(b'(');
                label.extend_from_slice(&choice_bytes);
                label.push(b')');
                set_base(
                    &mut param,
                    ParamKind::Choice,
                    &label,
                    mask_from_bytes(&mask_bytes),
                );
                position = end;
                params.push(std::mem::replace(&mut param, ParamBuilder::new()));
                prev = PrevRef::Index(params.len().saturating_sub(1));
            }
            c if c == u16::from(b'<') => {
                let allowed = match prev {
                    PrevRef::Current => {
                        matches!(param.kind, Some(ParamKind::Array | ParamKind::Function))
                    }
                    PrevRef::Index(i) => params.get(i).is_some_and(|p| {
                        matches!(p.kind, Some(ParamKind::Array | ParamKind::Function))
                    }),
                };
                if allowed {
                    let end = find_closing(&units, position, u16::from(b'<'), u16::from(b'>'));
                    let subtype = crate::text::units_slice_wtf8(
                        &units,
                        position.saturating_add(1),
                        end.min(units.len()),
                    );
                    with_prev(&mut params, &mut param, prev, |p| {
                        p.subtype = Some(subtype.into_boxed_slice());
                    });
                    position = end;
                } else {
                    let value = match prev {
                        PrevRef::Current => param.type_label.clone(),
                        PrevRef::Index(i) => params
                            .get(i)
                            .map(|p| p.type_label.clone())
                            .unwrap_or_default(),
                    };
                    return Err(SignatureError {
                        code: SignatureErrorCode::S0401,
                        offset: position,
                        value: if value.is_empty() { None } else { Some(value) },
                    });
                }
            }
            _ => {}
        }
        position += 1;
    }

    let mut out = Vec::with_capacity(params.len());
    for pb in params {
        let min = if pb.quant.first() == Some(&b'?') {
            0
        } else {
            1
        };
        let many = pb.quant.first() == Some(&b'+');
        let lazy = pb.quant.get(1) == Some(&b'?');
        out.push(Param {
            kind: pb.kind.unwrap_or(ParamKind::Any),
            accepts: pb.base_mask,
            min,
            many,
            lazy,
            context: pb.context,
            context_accepts: pb.context_accepts,
            context_always: pb.context_always,
            subtype: pb.subtype,
        });
    }
    Ok(Signature {
        definition: definition.to_vec().into_boxed_slice(),
        params: out,
    })
}

impl Signature {
    /// Parses a signature definition.
    pub fn parse(definition: &[u8]) -> Result<Signature, SignatureError> {
        parse_signature(definition)
    }

    /// Returns the original definition bytes.
    pub fn definition(&self) -> &[u8] {
        &self.definition
    }

    /// Returns the parsed parameter list.
    pub fn params(&self) -> &[Param] {
        &self.params
    }
}
impl fmt::Display for Signature {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}", self.definition)
    }
}
