//! Public AST and program data structures.

use std::ops::{BitOr, BitOrAssign};

use crate::error::Error;
use crate::signature::Signature;
use crate::text::TextRef;

/// Index of a node in [`Program::nodes`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NodeId(pub u32);

impl NodeId {
    /// Returns the raw index.
    pub const fn index(self) -> usize {
        self.0 as usize
    }
}

/// Interned name of a variable, field, focus/index binding, or synthetic
/// parent label. Symbol ids are dense and start at zero.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Symbol(pub u32);

impl Symbol {
    /// Returns the raw id.
    pub const fn index(self) -> usize {
        self.0 as usize
    }
}

/// Index of a parent slot in [`Program::slots`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SlotId(pub u32);

/// Index of a parsed signature in a program's signature table.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SignatureId(pub u32);

/// Sentinel stored in lambda nodes without a signature.
pub const NO_SIGNATURE: SignatureId = SignatureId(u32::MAX);

/// A half-open range into one of a program's shared pools.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct List {
    /// First index in the pool.
    pub start: u32,
    /// Number of entries.
    pub len: u32,
}

impl List {
    /// Creates an empty range.
    pub const fn empty() -> Self {
        List { start: 0, len: 0 }
    }

    /// Returns the number of entries.
    pub const fn len(self) -> usize {
        self.len as usize
    }

    /// Reports whether the range is empty.
    pub const fn is_empty(self) -> bool {
        self.len == 0
    }
}

/// A boolean or null literal.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ValueLit {
    /// JSON `null`.
    Null,
    /// A boolean literal.
    Bool(bool),
}

/// Flags attached to a processed AST node.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct NodeFlags(u16);

impl NodeFlags {
    /// No flags.
    pub const EMPTY: NodeFlags = NodeFlags(0);
    /// `keepArray`: preserve a single-element array from this step.
    pub const KEEP_ARRAY: NodeFlags = NodeFlags(1 << 0);
    /// `keepSingletonArray`: path keeps a singleton result as an array.
    pub const KEEP_SINGLETON_ARRAY: NodeFlags = NodeFlags(1 << 1);
    /// `consarray`: an array constructor used as a path step.
    pub const CONS_ARRAY: NodeFlags = NodeFlags(1 << 2);
    /// `tuple`: the node participates in tuple-stream evaluation.
    pub const TUPLE: NodeFlags = NodeFlags(1 << 3);
    /// `thunk`: a tail-call thunk lambda.
    pub const THUNK: NodeFlags = NodeFlags(1 << 4);

    /// Tests whether all bits of `other` are present.
    pub const fn contains(self, other: NodeFlags) -> bool {
        self.0 & other.0 == other.0
    }

    /// Tests whether no flags are set.
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// Returns the raw bits.
    pub const fn bits(self) -> u16 {
        self.0
    }

    /// Inserts all bits of `other`.
    pub fn insert(&mut self, other: NodeFlags) {
        self.0 |= other.0;
    }

    /// Removes all bits of `other`.
    pub fn remove(&mut self, other: NodeFlags) {
        self.0 &= !other.0;
    }
}

impl BitOr for NodeFlags {
    type Output = NodeFlags;

    fn bitor(self, rhs: NodeFlags) -> NodeFlags {
        NodeFlags(self.0 | rhs.0)
    }
}

impl BitOrAssign for NodeFlags {
    fn bitor_assign(&mut self, rhs: NodeFlags) {
        self.0 |= rhs.0;
    }
}

/// Opening delimiter of a template string.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TemplateOpen {
    /// `«...»`.
    Guillemet,
    /// `<<...>>`.
    Angle,
}

impl TemplateOpen {
    /// Returns the opening delimiter bytes.
    pub const fn open_bytes(self) -> &'static [u8] {
        match self {
            TemplateOpen::Guillemet => "«".as_bytes(),
            TemplateOpen::Angle => b"<<",
        }
    }

    /// Returns the closing delimiter bytes.
    pub const fn close_bytes(self) -> &'static [u8] {
        match self {
            TemplateOpen::Guillemet => "»".as_bytes(),
            TemplateOpen::Angle => b">>",
        }
    }

    /// Returns the opening delimiter length in UTF-16 code units.
    pub(crate) const fn open_len(self) -> usize {
        match self {
            TemplateOpen::Guillemet => 1,
            TemplateOpen::Angle => 2,
        }
    }

    /// Returns the closing delimiter length in UTF-16 code units.
    pub(crate) const fn close_len(self) -> usize {
        match self {
            TemplateOpen::Guillemet => 1,
            TemplateOpen::Angle => 2,
        }
    }
}

/// Flags of a regular expression literal.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct RegexFlags(u8);

impl RegexFlags {
    /// Global matching (`g`); JSONata always adds it.
    pub const GLOBAL: RegexFlags = RegexFlags(1 << 0);
    /// Case-insensitive matching (`i`).
    pub const IGNORE_CASE: RegexFlags = RegexFlags(1 << 1);
    /// Multiline matching (`m`).
    pub const MULTILINE: RegexFlags = RegexFlags(1 << 2);

    /// Creates flags from raw bits.
    pub const fn from_bits(bits: u8) -> Self {
        RegexFlags(bits & 0b111)
    }

    /// Returns the raw bits.
    pub const fn bits(self) -> u8 {
        self.0
    }

    /// Tests whether `other` is wholly contained in these flags.
    pub const fn contains(self, other: RegexFlags) -> bool {
        self.0 & other.0 == other.0
    }

    /// Returns the canonical JavaScript flag string (`g`, `gi`, `gm`, `gim`).
    pub const fn as_str(self) -> &'static str {
        match self.0 & 0b111 {
            0 => "",
            1 => "g",
            2 => "i",
            3 => "gi",
            4 => "m",
            5 => "gm",
            6 => "im",
            _ => "gim",
        }
    }

    /// Returns the canonical flag string bytes.
    pub const fn as_bytes(self) -> &'static [u8] {
        self.as_str().as_bytes()
    }
}

impl BitOr for RegexFlags {
    type Output = RegexFlags;

    fn bitor(self, rhs: RegexFlags) -> RegexFlags {
        RegexFlags(self.0 | rhs.0)
    }
}

impl BitOrAssign for RegexFlags {
    fn bitor_assign(&mut self, rhs: RegexFlags) {
        self.0 |= rhs.0;
    }
}

/// Binary operators that survive post-processing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BinaryOp {
    /// `+`.
    Add,
    /// `-`.
    Sub,
    /// `*`.
    Mul,
    /// `/`.
    Div,
    /// `%`.
    Mod,
    /// `=`.
    Eq,
    /// `!=`.
    Ne,
    /// `<`.
    Lt,
    /// `<=`.
    Le,
    /// `>`.
    Gt,
    /// `>=`.
    Ge,
    /// `&` string concatenation.
    Concat,
    /// `and`.
    And,
    /// `or`.
    Or,
    /// `in`.
    In,
    /// `..` range.
    Range,
}

impl BinaryOp {
    /// Returns the source spelling of the operator.
    pub const fn as_str(self) -> &'static str {
        match self {
            BinaryOp::Add => "+",
            BinaryOp::Sub => "-",
            BinaryOp::Mul => "*",
            BinaryOp::Div => "/",
            BinaryOp::Mod => "%",
            BinaryOp::Eq => "=",
            BinaryOp::Ne => "!=",
            BinaryOp::Lt => "<",
            BinaryOp::Le => "<=",
            BinaryOp::Gt => ">",
            BinaryOp::Ge => ">=",
            BinaryOp::Concat => "&",
            BinaryOp::And => "and",
            BinaryOp::Or => "or",
            BinaryOp::In => "in",
            BinaryOp::Range => "..",
        }
    }
}

/// The kind and payload of a processed AST node.
///
/// `L` is the list-handle type: parsed programs use [`List`] ranges into shared
/// pools. Numbers are split into three variants so the enum stays compact.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum NodeKind<L = List> {
    /// A field/name step.
    Name {
        /// Interned field name.
        symbol: Symbol,
    },
    /// A variable reference (`$name`).
    Variable {
        /// Interned variable name (empty for `$`).
        symbol: Symbol,
    },
    /// A string literal.
    String {
        /// WTF-8 literal bytes in the program text pool.
        text: TextRef,
    },
    /// An exact 64-bit integer literal.
    Int(i64),
    /// An IEEE-754 double literal.
    Num(f64),
    /// A number whose original decimal text is preserved.
    Big(TextRef),
    /// A boolean or null literal.
    Value(ValueLit),
    /// A regular expression literal.
    Regex {
        /// Pattern bytes (already normalized like `RegExp.source`).
        pattern: TextRef,
        /// Flags; JSONata literals always include `g`.
        flags: RegexFlags,
    },
    /// Single-level field wildcard (`*`).
    Wildcard,
    /// Multi-level descendant wildcard (`**`).
    Descendant,
    /// Parent operator (`%`).
    Parent {
        /// Slot carrying the parent binding label and resolution state.
        slot: SlotId,
    },
    /// A binary operator application.
    Binary {
        /// Operator variant.
        op: BinaryOp,
        /// Left operand.
        lhs: NodeId,
        /// Right operand.
        rhs: NodeId,
    },
    /// A variable binding (`:=`).
    Bind {
        /// Variable being bound.
        lhs: NodeId,
        /// Value expression.
        rhs: NodeId,
    },
    /// Function application chain (`~>`).
    Apply {
        /// Left operand (value passed as first argument).
        lhs: NodeId,
        /// Right operand (function call).
        rhs: NodeId,
    },
    /// Unary numeric negation surviving literal folding.
    Negate {
        /// Operand.
        expr: NodeId,
    },
    /// Array constructor (`[...]`).
    Array {
        /// Item expressions.
        items: L,
    },
    /// Object constructor (`{...}`).
    Object {
        /// Key/value pairs.
        pairs: L,
    },
    /// Parenthesized expression block.
    Block {
        /// Expressions in order.
        expressions: L,
    },
    /// Function invocation.
    Function {
        /// Procedure expression.
        procedure: NodeId,
        /// Argument expressions.
        arguments: L,
    },
    /// Partial function application containing placeholders.
    Partial {
        /// Procedure expression.
        procedure: NodeId,
        /// Argument expressions; placeholders are [`NodeKind::Placeholder`].
        arguments: L,
    },
    /// Placeholder `?` inside a partial application.
    Placeholder,
    /// Lambda function definition. A declared signature, if any, lives in
    /// [`NodeExtras::signature`].
    Lambda {
        /// Variable parameter expressions.
        arguments: L,
        /// Function body (possibly a tail-call thunk).
        body: NodeId,
    },
    /// Conditional / ternary / elvis / coalescing expression.
    Condition {
        /// Condition expression.
        condition: NodeId,
        /// True branch.
        then: NodeId,
        /// False branch; absent for `cond ? then`.
        otherwise: NodeId,
    },
    /// Object transformer (`|pattern|update,delete|`).
    Transform {
        /// Pattern expression.
        pattern: NodeId,
        /// Update expression.
        update: NodeId,
        /// Optional delete expression.
        delete: NodeId,
    },
    /// Template string.
    Template {
        /// Opening delimiter kind.
        open: TemplateOpen,
        /// Text and expression parts.
        parts: L,
    },
    /// Location path.
    Path {
        /// Path steps.
        steps: L,
    },
    /// Order-by step (`^`).
    Sort {
        /// Sort terms.
        terms: L,
    },
}

/// Sentinel used for absent optional node children in [`NodeKind`].
pub const NO_NODE: NodeId = NodeId(u32::MAX);

/// One processed AST node: a kind carrying its data plus its UTF-16 source
/// position.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Node {
    /// Node kind and payload.
    pub kind: NodeKind,
    /// UTF-16 code unit offset reported by the reference parser, when present.
    pub position: Option<u32>,
}

/// A key/value expression pair in an object constructor or group-by clause.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pair {
    /// Key expression.
    pub key: NodeId,
    /// Value expression.
    pub value: NodeId,
}

/// One template string part.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// Literal text bytes.
    Text(TextRef),
    /// Embedded expression and its opening brace position.
    Expression {
        /// Expression node.
        expression: NodeId,
        /// Position of the `{` that opened the expression.
        position: Option<u32>,
    },
}

/// One order-by term.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Term {
    /// Whether the term sorts descending (`>`).
    pub descending: bool,
    /// Sort key expression.
    pub expression: NodeId,
}

/// One predicate or stage entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    /// A filter expression.
    Filter {
        /// Predicate expression.
        expression: NodeId,
        /// Position of the opening `[`.
        position: Option<u32>,
    },
    /// An index binding created by `#`.
    Index {
        /// Bound index variable name.
        name: Symbol,
        /// Position of the `#` operator.
        position: Option<u32>,
    },
}

/// A parent-operator ancestry slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Slot {
    /// Interned binding label (for example `!0`).
    pub label: Symbol,
    /// Remaining levels up to the parent; zero once resolved.
    pub level: i32,
    /// Slot creation index.
    pub index: i32,
}

/// A group-by clause attached to a node.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Group {
    /// Key/value expressions evaluated per group.
    pub pairs: List,
    /// Position of the `{` introducing the group.
    pub position: Option<u32>,
}

/// Optional metadata attached to a node, stored out of line to keep
/// [`Node`] small.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NodeExtras {
    /// Node flags such as `keepArray` and `tuple`.
    pub flags: NodeFlags,
    /// Predicate filters, as a range in [`Program::stage_list`].
    pub predicate: Option<List>,
    /// Path stages (filters and index bindings), as a range in
    /// [`Program::stage_list`].
    pub stages: Option<List>,
    /// Group-by clause for `{...}` grouping.
    pub group: Option<Group>,
    /// Focus variable bound by `@`.
    pub focus: Option<Symbol>,
    /// Index variable bound by `#` when no stages are present.
    pub index: Option<Symbol>,
    /// Ancestor slot recorded during ancestry resolution.
    pub ancestor: Option<SlotId>,
    /// Parsed signature of a lambda node, when it declared one.
    pub signature: Option<SignatureId>,
}

/// A parsed, processed and immutable JSONata program.
///
/// Programs are `Send + Sync` and contain no interior mutability.
#[derive(Debug)]
pub struct Program {
    pub(crate) nodes: Vec<Node>,
    pub(crate) root: NodeId,
    pub(crate) node_pool: Vec<NodeId>,
    pub(crate) pair_pool: Vec<Pair>,
    pub(crate) part_pool: Vec<Part>,
    pub(crate) term_pool: Vec<Term>,
    pub(crate) stage_pool: Vec<Stage>,
    pub(crate) slots: Vec<Slot>,
    pub(crate) symbols: Vec<TextRef>,
    pub(crate) signatures: Vec<Signature>,
    pub(crate) text: Vec<u8>,
    pub(crate) extras_index: Vec<u32>,
    pub(crate) extras: Vec<NodeExtras>,
}

impl Program {
    /// Returns the root node id.
    pub fn root(&self) -> NodeId {
        self.root
    }

    /// Returns all nodes.
    pub fn nodes(&self) -> &[Node] {
        &self.nodes
    }

    /// Returns the node with `id`, if it exists.
    pub fn node(&self, id: NodeId) -> Option<&Node> {
        self.nodes.get(id.index())
    }

    /// Returns the child node-id list stored in `node_pool`.
    pub fn node_list(&self, list: List) -> &[NodeId] {
        slice(&self.node_pool, list)
    }

    /// Returns the pair list stored in `pair_pool`.
    pub fn pair_list(&self, list: List) -> &[Pair] {
        slice(&self.pair_pool, list)
    }

    /// Returns the template part list stored in `part_pool`.
    pub fn part_list(&self, list: List) -> &[Part] {
        slice(&self.part_pool, list)
    }

    /// Returns the sort term list stored in `term_pool`.
    pub fn term_list(&self, list: List) -> &[Term] {
        slice(&self.term_pool, list)
    }

    /// Returns the stage list stored in `stage_pool`.
    pub fn stage_list(&self, list: List) -> &[Stage] {
        slice(&self.stage_pool, list)
    }

    /// Returns the literal text bytes for `text` without allocating.
    pub fn text(&self, text: TextRef) -> &[u8] {
        let Some(start) = usize::try_from(text.off).ok() else {
            return &[];
        };
        let Some(end) = start.checked_add(text.len as usize) else {
            return &[];
        };
        self.text.get(start..end).unwrap_or(&[])
    }

    /// Returns the bytes of an interned symbol without allocating.
    pub fn symbol_bytes(&self, symbol: Symbol) -> &[u8] {
        match self.symbols.get(symbol.index()) {
            Some(&text) => self.text(text),
            None => &[],
        }
    }

    /// Returns the number of interned symbols.
    pub fn symbol_count(&self) -> usize {
        self.symbols.len()
    }

    /// Returns all slots.
    pub fn slots(&self) -> &[Slot] {
        &self.slots
    }

    /// Returns the slot with `id`, if it exists.
    pub fn slot(&self, id: SlotId) -> Option<&Slot> {
        self.slots.get(id.0 as usize)
    }

    /// Returns the parsed signature with `id`, if it exists.
    pub fn signature(&self, id: SignatureId) -> Option<&Signature> {
        if id == NO_SIGNATURE {
            None
        } else {
            self.signatures.get(id.0 as usize)
        }
    }

    /// Returns the signature attached to a lambda node, if it has one.
    pub fn lambda_signature(&self, id: NodeId) -> Option<&Signature> {
        let signature = self.extras(id)?.signature?;
        self.signature(signature)
    }

    /// Returns the out-of-line metadata for a node, if any.
    pub fn extras(&self, id: NodeId) -> Option<&NodeExtras> {
        let encoded = *self.extras_index.get(id.index())?;
        if encoded == 0 {
            None
        } else {
            let index = usize::try_from(encoded.saturating_sub(1)).ok()?;
            self.extras.get(index)
        }
    }

    /// Returns the flags on a node (empty when it has no extras).
    pub fn flags(&self, id: NodeId) -> NodeFlags {
        self.extras(id).map_or(NodeFlags::EMPTY, |e| e.flags)
    }

    /// Appends the JSON AST dump expected by `tools/check-ast.mjs` to `out`.
    pub fn write_ast(&self, out: &mut Vec<u8>) {
        crate::export::write_ast(self, out);
    }

    /// Parses an expression into a program.
    ///
    /// Convenience wrapper around [`crate::parse`].
    pub fn parse(src: &[u8]) -> Result<Program, Error> {
        crate::parse(src)
    }
}

fn slice<T>(pool: &[T], list: List) -> &[T] {
    let Ok(start) = usize::try_from(list.start) else {
        return &[];
    };
    let Some(end) = start.checked_add(list.len as usize) else {
        return &[];
    };
    pool.get(start..end).unwrap_or(&[])
}
