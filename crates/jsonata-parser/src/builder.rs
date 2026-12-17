//! Mutable program builder and final compact program construction.

use std::collections::HashMap;

use crate::ast::{
    Group, List, Node, NodeExtras, NodeFlags, NodeId, NodeKind, Pair, Part, Program, SignatureId,
    Slot, SlotId, Stage, Symbol, Term,
};
use crate::signature::Signature;
use crate::text::{TextPool, TextRef};

/// One node of the persistent rope holding unresolved ancestor slots.
#[derive(Clone, Copy, Debug)]
pub(crate) enum SeekNode {
    /// A single slot.
    Leaf(SlotId),
    /// `left` followed by one `slot`.
    Append { left: u32, slot: SlotId },
    /// `left` followed by `right`.
    Concat { left: u32, right: u32 },
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct BNode {
    pub kind: NodeKind<u32>,
    pub pos: Option<u32>,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct BGroup {
    pub pairs: u32,
    pub position: Option<u32>,
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct BExtras {
    pub flags: NodeFlags,
    pub predicate: Option<u32>,
    pub stages: Option<u32>,
    pub group: Option<BGroup>,
    pub focus: Option<Symbol>,
    pub index: Option<Symbol>,
    pub ancestor: Option<SlotId>,
    pub seeking: Option<u32>,
    pub signature: Option<SignatureId>,
    pub path_validated: bool,
}

/// Internal mutable representation used while post-processing an expression.
pub(crate) struct Builder {
    pub nodes: Vec<BNode>,
    pub extras_index: Vec<u32>,
    pub extras: Vec<BExtras>,
    pub node_lists: Vec<Vec<NodeId>>,
    pub pair_lists: Vec<Vec<Pair>>,
    pub part_lists: Vec<Vec<Part>>,
    pub term_lists: Vec<Vec<Term>>,
    pub stage_lists: Vec<Vec<Stage>>,
    pub seeking_nodes: Vec<SeekNode>,
    pub text: TextPool,
    pub symbols: Vec<TextRef>,
    pub sym_map: HashMap<Box<[u8]>, Symbol>,
    pub signatures: Vec<Signature>,
    pub slots: Vec<Slot>,
    pub ancestry: Vec<NodeId>,
    pub ancestor_label: u32,
    pub ancestor_index: i32,
    pub ancestry_work: u64,
}

impl Builder {
    pub(crate) fn new(text: TextPool, signatures: Vec<Signature>) -> Self {
        Builder {
            nodes: Vec::new(),
            extras_index: Vec::new(),
            extras: Vec::new(),
            node_lists: Vec::new(),
            pair_lists: Vec::new(),
            part_lists: Vec::new(),
            term_lists: Vec::new(),
            stage_lists: Vec::new(),
            seeking_nodes: Vec::new(),
            text,
            symbols: Vec::new(),
            sym_map: HashMap::new(),
            signatures,
            slots: Vec::new(),
            ancestry: Vec::new(),
            ancestor_label: 0,
            ancestor_index: 0,
            ancestry_work: 0,
        }
    }

    pub(crate) fn node(&self, id: NodeId) -> Option<BNode> {
        self.nodes.get(id.index()).copied()
    }

    pub(crate) fn add_node(&mut self, kind: NodeKind<u32>, pos: Option<u32>) -> NodeId {
        let id = NodeId(self.nodes.len() as u32);
        self.nodes.push(BNode { kind, pos });
        self.extras_index.push(0);
        id
    }

    pub(crate) fn set_kind(&mut self, id: NodeId, kind: NodeKind<u32>) {
        if let Some(n) = self.nodes.get_mut(id.index()) {
            n.kind = kind;
        }
    }

    pub(crate) fn extra(&self, id: NodeId) -> Option<BExtras> {
        let encoded = *self.extras_index.get(id.index())?;
        if encoded == 0 {
            None
        } else {
            self.extras.get(encoded as usize - 1).copied()
        }
    }

    pub(crate) fn ensure_extra(&mut self, id: NodeId) -> Option<&mut BExtras> {
        let slot = self.extras_index.get_mut(id.index())?;
        if *slot == 0 {
            let idx = self.extras.len() as u32 + 1;
            self.extras.push(BExtras::default());
            *slot = idx;
        }
        let idx = (*slot).saturating_sub(1) as usize;
        self.extras.get_mut(idx)
    }

    pub(crate) fn set_flag(&mut self, id: NodeId, flag: NodeFlags) {
        if let Some(e) = self.ensure_extra(id) {
            e.flags.insert(flag);
        }
    }

    pub(crate) fn flags_of(&self, id: NodeId) -> NodeFlags {
        self.extra(id).map_or(NodeFlags::EMPTY, |e| e.flags)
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

    pub(crate) fn add_stage_list(&mut self, list: Vec<Stage>) -> u32 {
        let id = self.stage_lists.len() as u32;
        self.stage_lists.push(list);
        id
    }

    pub(crate) fn append_seeking_head(&mut self, left: Option<u32>, slot: SlotId) -> u32 {
        let id = self.seeking_nodes.len() as u32;
        match left {
            Some(left) => self.seeking_nodes.push(SeekNode::Append { left, slot }),
            None => self.seeking_nodes.push(SeekNode::Leaf(slot)),
        }
        id
    }

    pub(crate) fn concat_seeking(&mut self, left: Option<u32>, right: Option<u32>) -> Option<u32> {
        match (left, right) {
            (None, right) => right,
            (left, None) => left,
            (Some(left), Some(right)) => {
                let id = self.seeking_nodes.len() as u32;
                self.seeking_nodes.push(SeekNode::Concat { left, right });
                Some(id)
            }
        }
    }

    pub(crate) fn intern_text(&mut self, t: TextRef) -> Symbol {
        let bytes = self.text.get(t);
        if let Some(&sym) = self.sym_map.get(bytes) {
            return sym;
        }
        let owned = bytes.to_vec().into_boxed_slice();
        let sym = Symbol(self.symbols.len() as u32);
        self.symbols.push(t);
        self.sym_map.insert(owned, sym);
        sym
    }

    pub(crate) fn intern_bytes(&mut self, bytes: &[u8]) -> Symbol {
        if let Some(&sym) = self.sym_map.get(bytes) {
            return sym;
        }
        let t = self.text.add(bytes);
        let sym = Symbol(self.symbols.len() as u32);
        self.symbols.push(t);
        self.sym_map.insert(bytes.to_vec().into_boxed_slice(), sym);
        sym
    }

    pub(crate) fn add_slot(&mut self, label: Symbol, level: i32, index: i32) -> SlotId {
        let id = SlotId(self.slots.len() as u32);
        self.slots.push(Slot {
            label,
            level,
            index,
        });
        id
    }

    pub(crate) fn node_list_len(&self, id: u32) -> usize {
        self.node_lists.get(id as usize).map_or(0, Vec::len)
    }

    pub(crate) fn node_list_at(&self, id: u32, index: usize) -> Option<NodeId> {
        self.node_lists
            .get(id as usize)
            .and_then(|l| l.get(index))
            .copied()
    }

    pub(crate) fn node_list_push(&mut self, id: u32, value: NodeId) {
        if let Some(list) = self.node_lists.get_mut(id as usize) {
            list.push(value);
        }
    }

    pub(crate) fn node_list_extend(&mut self, id: u32, values: &[NodeId]) {
        if let Some(list) = self.node_lists.get_mut(id as usize) {
            list.extend_from_slice(values);
        }
    }

    pub(crate) fn stage_list_push(&mut self, id: u32, value: Stage) {
        if let Some(list) = self.stage_lists.get_mut(id as usize) {
            list.push(value);
        }
    }

    pub(crate) fn finalize(mut self, root: NodeId) -> Program {
        let mut node_pool: Vec<NodeId> = Vec::new();
        let mut pair_pool: Vec<Pair> = Vec::new();
        let mut part_pool: Vec<Part> = Vec::new();
        let mut term_pool: Vec<Term> = Vec::new();
        let mut stage_pool: Vec<Stage> = Vec::new();

        let mut nodes = Vec::with_capacity(self.nodes.len());
        for bn in &self.nodes {
            let kind = convert_kind(
                bn.kind,
                &mut self.node_lists,
                &mut self.pair_lists,
                &mut self.part_lists,
                &mut self.term_lists,
                &mut node_pool,
                &mut pair_pool,
                &mut part_pool,
                &mut term_pool,
            );
            nodes.push(Node {
                kind,
                position: bn.pos,
            });
        }
        let mut extras = Vec::with_capacity(self.extras.len());
        for be in &self.extras {
            let predicate = be.predicate.map(|id| {
                let values = self
                    .stage_lists
                    .get_mut(id as usize)
                    .map(std::mem::take)
                    .unwrap_or_default();
                append_range(&mut stage_pool, values)
            });
            let stages = be.stages.map(|id| {
                let values = self
                    .stage_lists
                    .get_mut(id as usize)
                    .map(std::mem::take)
                    .unwrap_or_default();
                append_range(&mut stage_pool, values)
            });
            let group = be.group.map(|g| {
                let values = self
                    .pair_lists
                    .get_mut(g.pairs as usize)
                    .map(std::mem::take)
                    .unwrap_or_default();
                Group {
                    pairs: append_range(&mut pair_pool, values),
                    position: g.position,
                }
            });
            extras.push(NodeExtras {
                flags: be.flags,
                predicate,
                stages,
                group,
                focus: be.focus,
                index: be.index,
                ancestor: be.ancestor,
                signature: be.signature,
            });
        }
        Program {
            nodes,
            root,
            node_pool,
            pair_pool,
            part_pool,
            term_pool,
            stage_pool,
            slots: self.slots,
            symbols: self.symbols,
            signatures: self.signatures,
            text: self.text.into_bytes(),
            extras_index: self.extras_index,
            extras,
        }
    }
}

fn append_range<T>(pool: &mut Vec<T>, values: Vec<T>) -> List {
    let start = pool.len() as u32;
    let len = values.len() as u32;
    pool.extend(values);
    List { start, len }
}

#[allow(clippy::too_many_arguments)]
fn convert_kind(
    kind: NodeKind<u32>,
    node_lists: &mut [Vec<NodeId>],
    pair_lists: &mut [Vec<Pair>],
    part_lists: &mut [Vec<Part>],
    term_lists: &mut [Vec<Term>],
    node_pool: &mut Vec<NodeId>,
    pair_pool: &mut Vec<Pair>,
    part_pool: &mut Vec<Part>,
    term_pool: &mut Vec<Term>,
) -> NodeKind {
    let mut take_nodes = |id: u32, pool: &mut Vec<NodeId>| -> List {
        let values = node_lists
            .get_mut(id as usize)
            .map(std::mem::take)
            .unwrap_or_default();
        append_range(pool, values)
    };
    let mut take_pairs = |id: u32, pool: &mut Vec<Pair>| -> List {
        let values = pair_lists
            .get_mut(id as usize)
            .map(std::mem::take)
            .unwrap_or_default();
        append_range(pool, values)
    };
    let mut take_parts = |id: u32, pool: &mut Vec<Part>| -> List {
        let values = part_lists
            .get_mut(id as usize)
            .map(std::mem::take)
            .unwrap_or_default();
        append_range(pool, values)
    };
    let mut take_terms = |id: u32, pool: &mut Vec<Term>| -> List {
        let values = term_lists
            .get_mut(id as usize)
            .map(std::mem::take)
            .unwrap_or_default();
        append_range(pool, values)
    };
    match kind {
        NodeKind::Name { symbol } => NodeKind::Name { symbol },
        NodeKind::Variable { symbol } => NodeKind::Variable { symbol },
        NodeKind::String { text } => NodeKind::String { text },
        NodeKind::Int(v) => NodeKind::Int(v),
        NodeKind::Num(v) => NodeKind::Num(v),
        NodeKind::Big(t) => NodeKind::Big(t),
        NodeKind::Value(v) => NodeKind::Value(v),
        NodeKind::Regex { pattern, flags } => NodeKind::Regex { pattern, flags },
        NodeKind::Wildcard => NodeKind::Wildcard,
        NodeKind::Descendant => NodeKind::Descendant,
        NodeKind::Parent { slot } => NodeKind::Parent { slot },
        NodeKind::Binary { op, lhs, rhs } => NodeKind::Binary { op, lhs, rhs },
        NodeKind::Bind { lhs, rhs } => NodeKind::Bind { lhs, rhs },
        NodeKind::Apply { lhs, rhs } => NodeKind::Apply { lhs, rhs },
        NodeKind::Negate { expr } => NodeKind::Negate { expr },
        NodeKind::Array { items } => NodeKind::Array {
            items: take_nodes(items, node_pool),
        },
        NodeKind::Object { pairs } => NodeKind::Object {
            pairs: take_pairs(pairs, pair_pool),
        },
        NodeKind::Block { expressions } => NodeKind::Block {
            expressions: take_nodes(expressions, node_pool),
        },
        NodeKind::Function {
            procedure,
            arguments,
        } => NodeKind::Function {
            procedure,
            arguments: take_nodes(arguments, node_pool),
        },
        NodeKind::Partial {
            procedure,
            arguments,
        } => NodeKind::Partial {
            procedure,
            arguments: take_nodes(arguments, node_pool),
        },
        NodeKind::Placeholder => NodeKind::Placeholder,
        NodeKind::Lambda { arguments, body } => NodeKind::Lambda {
            arguments: take_nodes(arguments, node_pool),
            body,
        },
        NodeKind::Condition {
            condition,
            then,
            otherwise,
        } => NodeKind::Condition {
            condition,
            then,
            otherwise,
        },
        NodeKind::Transform {
            pattern,
            update,
            delete,
        } => NodeKind::Transform {
            pattern,
            update,
            delete,
        },
        NodeKind::Template { open, parts } => NodeKind::Template {
            open,
            parts: take_parts(parts, part_pool),
        },
        NodeKind::Path { steps } => NodeKind::Path {
            steps: take_nodes(steps, node_pool),
        },
        NodeKind::Sort { terms } => NodeKind::Sort {
            terms: take_terms(terms, term_pool),
        },
    }
}
