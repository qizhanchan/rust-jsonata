//! Mutable raw AST arena used during parsing and post-processing.

use crate::ast::{BinaryOp, NodeId, Pair, Part, SignatureId, TemplateOpen, Term, ValueLit};
use crate::lexer::{NumLit, Op};
use crate::text::TextRef;

/// Binary operators present before post-processing (including the syntactic
/// operators that are rewritten into paths, filters, binds, and so on).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RawBinaryOp {
    Dot,
    Filter,
    Bind,
    Focus,
    Index,
    Apply,
    Binary(BinaryOp),
}

/// Spelling of a condition-producing operator.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ConditionOp {
    Question,
    Elvis,
    Coalesce,
}

impl ConditionOp {
    pub(crate) const fn bytes(self) -> &'static [u8] {
        match self {
            ConditionOp::Question => b"?",
            ConditionOp::Elvis => b"?:",
            ConditionOp::Coalesce => b"??",
        }
    }
}

/// Raw node kinds, closely following the reference parser's intermediate AST.
#[derive(Clone, Copy, Debug)]
pub(crate) enum RawKind {
    End,
    Name(TextRef),
    Variable(TextRef),
    String(TextRef),
    Number(NumLit),
    Value(ValueLit),
    Regex {
        pattern: TextRef,
        flags: crate::ast::RegexFlags,
    },
    Operator(Op),
    Wildcard,
    Descendant,
    Parent,
    TemplateStart(TemplateOpen),
    Template {
        open: TemplateOpen,
        parts: u32,
    },
    TemplateText(TextRef),
    TemplateEnd(TemplateOpen),
    Binary {
        op: RawBinaryOp,
        lhs: NodeId,
        rhs: NodeId,
    },
    Object {
        lhs: Option<NodeId>,
        pairs: u32,
    },
    Array {
        items: u32,
    },
    Block {
        expressions: u32,
    },
    Function {
        procedure: NodeId,
        arguments: u32,
    },
    Partial {
        procedure: NodeId,
        arguments: u32,
    },
    Lambda {
        arguments: u32,
        body: NodeId,
        signature: SignatureId,
    },
    Condition {
        op: ConditionOp,
        condition: NodeId,
        then: NodeId,
        otherwise: Option<NodeId>,
    },
    Transform {
        pattern: NodeId,
        update: NodeId,
        delete: Option<NodeId>,
    },
    OrderBy {
        lhs: NodeId,
        terms: u32,
    },
    Negate {
        expr: NodeId,
    },
}

/// One raw AST node.
#[derive(Clone, Copy, Debug)]
pub(crate) struct RawNode {
    pub kind: RawKind,
    pub pos: Option<u32>,
    pub keep_array: bool,
}

impl RawNode {
    pub(crate) fn new(kind: RawKind, pos: Option<u32>) -> Self {
        RawNode {
            kind,
            pos,
            keep_array: false,
        }
    }
}

/// Arena holding raw nodes and their list pools.
#[derive(Debug)]
pub(crate) struct RawArena {
    pub nodes: Vec<RawNode>,
    pub node_lists: Vec<Vec<NodeId>>,
    pub pair_lists: Vec<Vec<Pair>>,
    pub part_lists: Vec<Vec<Part>>,
    pub term_lists: Vec<Vec<Term>>,
}

const DUMMY_RAW: RawNode = RawNode {
    kind: RawKind::End,
    pos: None,
    keep_array: false,
};

impl RawArena {
    pub(crate) fn new() -> Self {
        RawArena {
            nodes: Vec::new(),
            node_lists: Vec::new(),
            pair_lists: Vec::new(),
            part_lists: Vec::new(),
            term_lists: Vec::new(),
        }
    }

    pub(crate) fn add_node(&mut self, kind: RawKind, pos: Option<u32>) -> NodeId {
        let id = NodeId(self.nodes.len() as u32);
        self.nodes.push(RawNode::new(kind, pos));
        id
    }

    pub(crate) fn node(&self, id: NodeId) -> RawNode {
        self.nodes.get(id.index()).copied().unwrap_or(DUMMY_RAW)
    }

    pub(crate) fn set_kind(&mut self, id: NodeId, kind: RawKind) {
        if let Some(n) = self.nodes.get_mut(id.index()) {
            n.kind = kind;
        }
    }

    pub(crate) fn set_keep_array(&mut self, id: NodeId) {
        if let Some(n) = self.nodes.get_mut(id.index()) {
            n.keep_array = true;
        }
    }

    pub(crate) fn add_node_list(&mut self, list: Vec<NodeId>) -> u32 {
        let id = self.node_lists.len() as u32;
        self.node_lists.push(list);
        id
    }

    pub(crate) fn add_pair_list(&mut self, list: Vec<Pair>) -> u32 {
        let id = self.pair_lists.len() as u32;
        self.pair_lists.push(list);
        id
    }

    pub(crate) fn add_part_list(&mut self, list: Vec<Part>) -> u32 {
        let id = self.part_lists.len() as u32;
        self.part_lists.push(list);
        id
    }

    pub(crate) fn add_term_list(&mut self, list: Vec<Term>) -> u32 {
        let id = self.term_lists.len() as u32;
        self.term_lists.push(list);
        id
    }

    pub(crate) fn node_list(&self, id: u32) -> &[NodeId] {
        self.node_lists.get(id as usize).map_or(&[], Vec::as_slice)
    }

    pub(crate) fn pair_list(&self, id: u32) -> &[Pair] {
        self.pair_lists.get(id as usize).map_or(&[], Vec::as_slice)
    }

    pub(crate) fn part_list(&self, id: u32) -> &[Part] {
        self.part_lists.get(id as usize).map_or(&[], Vec::as_slice)
    }

    pub(crate) fn term_list(&self, id: u32) -> &[Term] {
        self.term_lists.get(id as usize).map_or(&[], Vec::as_slice)
    }
}
