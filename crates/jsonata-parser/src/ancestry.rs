//! Parent-operator ancestry resolution for processed AST nodes.

use crate::ast::{NodeFlags, NodeId, NodeKind, SlotId};
use crate::builder::{Builder, SeekNode};
use crate::error::{Error, ErrorCode, ErrorValue};

/// Total ancestry traversal steps allowed for one parse. Real expressions use
/// far fewer; hostile expressions such as long runs of `%` hit the limit with
/// `U1003` instead of quadratic blow-up.
const MAX_ANCESTRY_WORK: u64 = 10_000_000;

#[derive(Clone, Copy)]
enum SeekVisit {
    Node(u32),
    Slot(SlotId),
}

impl Builder {
    pub(crate) fn spend_ancestry(&mut self, work: u64) -> Result<(), Error> {
        let next = self.ancestry_work.saturating_add(work);
        if next > MAX_ANCESTRY_WORK {
            return Err(Error::new(ErrorCode::U1003, None));
        }
        self.ancestry_work = next;
        Ok(())
    }

    pub(crate) fn seeking_for(&mut self, node: NodeId) -> Result<Vec<SlotId>, Error> {
        let head = self.extra(node).and_then(|e| e.seeking);
        self.collect_seeking(head)
    }

    fn collect_seeking(&mut self, head: Option<u32>) -> Result<Vec<SlotId>, Error> {
        let mut out = Vec::new();
        let Some(head) = head else {
            return Ok(out);
        };
        let mut stack = vec![SeekVisit::Node(head)];
        while let Some(visit) = stack.pop() {
            self.spend_ancestry(1)?;
            match visit {
                SeekVisit::Slot(slot) => out.push(slot),
                SeekVisit::Node(id) => match self.seeking_nodes.get(id as usize).copied() {
                    Some(SeekNode::Leaf(slot)) => out.push(slot),
                    Some(SeekNode::Append { left, slot }) => {
                        stack.push(SeekVisit::Slot(slot));
                        stack.push(SeekVisit::Node(left));
                    }
                    Some(SeekNode::Concat { left, right }) => {
                        stack.push(SeekVisit::Node(right));
                        stack.push(SeekVisit::Node(left));
                    }
                    None => {}
                },
            }
        }
        Ok(out)
    }

    pub(crate) fn append_seeking(&mut self, node: NodeId, slot: SlotId) {
        let head = self.extra(node).and_then(|e| e.seeking);
        let new_head = self.append_seeking_head(head, slot);
        if let Some(extra) = self.ensure_extra(node) {
            extra.seeking = Some(new_head);
        }
    }

    pub(crate) fn push_ancestry(&mut self, result: NodeId, value: NodeId) {
        let value_head = self.extra(value).and_then(|e| e.seeking);
        let parent_slot = match self.node(value).map(|n| n.kind) {
            Some(NodeKind::Parent { slot }) => Some(slot),
            _ => None,
        };
        let combined = match parent_slot {
            Some(slot) => Some(self.append_seeking_head(value_head, slot)),
            None => value_head,
        };
        let Some(combined) = combined else {
            return;
        };
        let result_head = self.extra(result).and_then(|e| e.seeking);
        let out = self.concat_seeking(result_head, Some(combined));
        if let Some(extra) = self.ensure_extra(result) {
            extra.seeking = out;
        }
    }

    pub(crate) fn seek_parent(
        &mut self,
        node_id: NodeId,
        slot_id: SlotId,
    ) -> Result<SlotId, Error> {
        self.spend_ancestry(1)?;
        let Some(node) = self.node(node_id) else {
            let mut err = Error::new(ErrorCode::S0217, None);
            err = err.with_token(ErrorValue::from_bytes(b"path"));
            return Err(err);
        };
        match node.kind {
            NodeKind::Name { .. } | NodeKind::Wildcard => {
                if let Some(slot) = self.slots.get_mut(slot_id.0 as usize) {
                    slot.level = slot.level.saturating_sub(1);
                }
                let level = self
                    .slots
                    .get(slot_id.0 as usize)
                    .map_or(0, |slot| slot.level);
                if level == 0 {
                    let existing = self.extra(node_id).and_then(|e| e.ancestor);
                    if let Some(ancestor) = existing {
                        let label = self.slots.get(ancestor.0 as usize).map(|slot| slot.label);
                        let parent_index =
                            self.slots.get(slot_id.0 as usize).map(|slot| slot.index);
                        if let (Some(label), Some(index)) = (label, parent_index) {
                            let parent_node = usize::try_from(index)
                                .ok()
                                .and_then(|i| self.ancestry.get(i).copied());
                            if let Some(parent_node) = parent_node
                                && let Some(NodeKind::Parent { slot: parent_slot }) =
                                    self.node(parent_node).map(|n| n.kind)
                                && let Some(ps) = self.slots.get_mut(parent_slot.0 as usize)
                            {
                                ps.label = label;
                            }
                        }
                    }
                    if let Some(extra) = self.ensure_extra(node_id) {
                        extra.ancestor = Some(slot_id);
                        extra.flags.insert(NodeFlags::TUPLE);
                    }
                }
            }
            NodeKind::Block { expressions } => {
                let len = self.node_list_len(expressions);
                if len > 0 {
                    self.set_flag(node_id, NodeFlags::TUPLE);
                    if let Some(last) = self.node_list_at(expressions, len - 1) {
                        return self.seek_parent(last, slot_id);
                    }
                }
            }
            NodeKind::Path { steps } => {
                self.set_flag(node_id, NodeFlags::TUPLE);
                let len = self.node_list_len(steps);
                if len > 0 {
                    let mut index = len - 1;
                    if let Some(first) = self.node_list_at(steps, index) {
                        let mut slot = self.seek_parent(first, slot_id)?;
                        if index == 0 {
                            return Ok(slot);
                        }
                        index -= 1;
                        while self.slots.get(slot.0 as usize).is_some_and(|s| s.level > 0) {
                            let Some(step) = self.node_list_at(steps, index) else {
                                break;
                            };
                            slot = self.seek_parent(step, slot)?;
                            if index == 0 {
                                break;
                            }
                            index -= 1;
                        }
                        return Ok(slot);
                    }
                }
            }
            NodeKind::Parent { .. } => {
                if let Some(s) = self.slots.get_mut(slot_id.0 as usize) {
                    s.level = s.level.saturating_add(1);
                }
            }
            _ => {
                let mut err = Error::new(ErrorCode::S0217, node.pos);
                err = err.with_token(ErrorValue::from_bytes(
                    crate::process::kind_type_name(&node.kind).as_bytes(),
                ));
                return Err(err);
            }
        }
        Ok(slot_id)
    }

    pub(crate) fn resolve_ancestry(&mut self, path: NodeId) -> Result<(), Error> {
        let Some(node) = self.node(path) else {
            return Ok(());
        };
        let NodeKind::Path { steps } = node.kind else {
            return Ok(());
        };
        let count = self.node_list_len(steps);
        if count == 0 {
            return Ok(());
        }
        let Some(last_id) = self.node_list_at(steps, count - 1) else {
            return Ok(());
        };
        let Some(last) = self.node(last_id) else {
            return Ok(());
        };
        let mut slots = self.seeking_for(last_id)?;
        if let NodeKind::Parent { slot } = last.kind {
            slots.push(slot);
        }
        for slot in slots {
            let mut current_slot = slot;
            let mut index: isize = count as isize - 2;
            while self
                .slots
                .get(current_slot.0 as usize)
                .is_some_and(|s| s.level > 0)
            {
                if index < 0 {
                    self.append_seeking(path, current_slot);
                    break;
                }
                let Some(mut step) = usize::try_from(index)
                    .ok()
                    .and_then(|i| self.node_list_at(steps, i))
                else {
                    break;
                };
                index -= 1;
                loop {
                    if index < 0 {
                        break;
                    }
                    let step_focus = self.extra(step).and_then(|e| e.focus).is_some();
                    if !step_focus {
                        break;
                    }
                    let next_index = usize::try_from(index).ok();
                    let next_step = next_index.and_then(|i| self.node_list_at(steps, i));
                    let next_focus = next_step
                        .and_then(|id| self.extra(id))
                        .and_then(|e| e.focus)
                        .is_some();
                    if !next_focus {
                        break;
                    }
                    if let Some(next) = next_step {
                        step = next;
                    }
                    index -= 1;
                }
                current_slot = self.seek_parent(step, current_slot)?;
            }
        }
        Ok(())
    }
}
