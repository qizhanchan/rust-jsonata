//! Compiles a parsed AST into bytecode.

use std::collections::HashMap;

use crate::error::Error;
use crate::meta::{self, Meta};
use crate::parser::{AssertKind, Ast, Class, Flags, Node, NodeId};

/// Maximum number of bytecode instructions.
const MAX_PROGRAM: usize = 100_000;

/// Bytecode opcode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Op {
    Char,
    Any,
    Class,
    Split,
    Jmp,
    SaveStart,
    SaveEnd,
    Clear,
    Assert,
    Backref,
    LoopSave,
    LoopCheck,
    Look,
    Accept,
}

/// A bytecode instruction.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Inst {
    pub(crate) op: Op,
    pub(crate) flags: u8,
    pub(crate) x: u32,
    pub(crate) y: u32,
    pub(crate) r: u32,
    pub(crate) cls: u32,
    pub(crate) g: u32,
}

impl Inst {
    fn new(op: Op) -> Self {
        Self {
            op,
            flags: 0,
            x: 0,
            y: 0,
            r: 0,
            cls: 0,
            g: 0,
        }
    }
}

/// Compiled immutable regular expression data.
#[derive(Debug)]
pub(crate) struct Compiled {
    pub(crate) code: Vec<Inst>,
    pub(crate) classes: Vec<Class>,
    pub(crate) ngroups: usize,
    pub(crate) num_regs: usize,
    pub(crate) flags: Flags,
    pub(crate) use_memo: bool,
    pub(crate) split_index: Vec<u32>,
    pub(crate) num_splits: usize,
    pub(crate) meta: Meta,
    pub(crate) names: HashMap<Vec<u8>, usize>,
}

struct Compiler {
    ngroups: usize,
    icase: bool,
    caps_slots: usize,
    num_loops: usize,
    code: Vec<Inst>,
    has_backref: bool,
    has_look: bool,
}

fn assert_flags(kind: AssertKind) -> u8 {
    match kind {
        AssertKind::Start => 0,
        AssertKind::End => 1,
        AssertKind::WordBoundary => 2,
        AssertKind::NotWordBoundary => 3,
    }
}

impl Compiler {
    fn emit(&mut self, inst: Inst) -> Result<usize, Error> {
        if self.code.len() >= MAX_PROGRAM {
            return Err(Error::syntax(0, "regular expression program is too large"));
        }
        let pc = self.code.len();
        self.code.push(inst);
        Ok(pc)
    }

    fn patch_x(&mut self, pc: usize, value: u32) {
        if let Some(inst) = self.code.get_mut(pc) {
            inst.x = value;
        }
    }

    fn patch_y(&mut self, pc: usize, value: u32) {
        if let Some(inst) = self.code.get_mut(pc) {
            inst.y = value;
        }
    }

    fn pc_value(value: usize) -> Result<u32, Error> {
        u32::try_from(value)
            .map_err(|_| Error::syntax(0, "regular expression program is too large"))
    }

    fn collect_groups(&self, ast: &Ast, id: NodeId, out: &mut Vec<usize>) {
        match ast.node(id) {
            Node::Group { index, child } => {
                if let Some(g) = index {
                    out.push(*g);
                }
                self.collect_groups(ast, *child, out);
            }
            Node::Concat(children) | Node::Alt(children) => {
                for &child in children {
                    self.collect_groups(ast, child, out);
                }
            }
            Node::Look { child, .. } | Node::Quant { child, .. } => {
                self.collect_groups(ast, *child, out);
            }
            _ => {}
        }
    }

    fn emit_clear(&mut self, groups: &[usize]) -> Result<(), Error> {
        for &g in groups {
            let mut inst = Inst::new(Op::Clear);
            inst.g = u32::try_from(g)
                .map_err(|_| Error::syntax(0, "regular expression program is too large"))?;
            self.emit(inst)?;
        }
        Ok(())
    }

    fn new_loop_slot(&mut self) -> Result<u32, Error> {
        let slot = self
            .caps_slots
            .checked_add(self.num_loops)
            .ok_or_else(|| Error::syntax(0, "regular expression program is too large"))?;
        self.num_loops += 1;
        u32::try_from(slot).map_err(|_| Error::syntax(0, "regular expression program is too large"))
    }

    fn compile_star(
        &mut self,
        ast: &Ast,
        child: NodeId,
        greedy: bool,
        backward: bool,
        groups: &[usize],
        slot: u32,
    ) -> Result<(), Error> {
        let loop_pc = self.code.len();
        let split_pc = self.emit(Inst::new(Op::Split))?;
        let body_pc = self.code.len();
        self.emit_clear(groups)?;
        let mut save = Inst::new(Op::LoopSave);
        save.x = slot;
        self.emit(save)?;
        self.compile_node(ast, child, backward)?;
        let mut check = Inst::new(Op::LoopCheck);
        check.x = slot;
        check.y = Self::pc_value(loop_pc)?;
        self.emit(check)?;
        let after = self.code.len();
        let body = Self::pc_value(body_pc)?;
        let after = Self::pc_value(after)?;
        if greedy {
            self.patch_x(split_pc, body);
            self.patch_y(split_pc, after);
        } else {
            self.patch_x(split_pc, after);
            self.patch_y(split_pc, body);
        }
        Ok(())
    }

    fn compile_quant(
        &mut self,
        ast: &Ast,
        child: NodeId,
        min: u32,
        max: Option<u32>,
        greedy: bool,
        backward: bool,
    ) -> Result<(), Error> {
        if max == Some(0) {
            return Ok(());
        }
        if min as usize > MAX_PROGRAM || matches!(max, Some(m) if m as usize > MAX_PROGRAM) {
            return Err(Error::syntax(0, "quantifier is too large"));
        }
        let mut groups = Vec::new();
        self.collect_groups(ast, child, &mut groups);
        // If the quantified body is a capturing group, its SaveStart and
        // SaveEnd overwrite both slots on every successful iteration, and
        // failed iterations restore through a backtracking frame. Clearing
        // those slots beforehand only costs trail memory on long loops.
        if let Node::Group {
            index: Some(outer), ..
        } = ast.node(child)
        {
            groups.retain(|g| g != outer);
        }
        let need_loop = match max {
            None => true,
            Some(m) => m > min,
        };
        let slot = if need_loop {
            Some(self.new_loop_slot()?)
        } else {
            None
        };
        for _ in 0..min {
            self.emit_clear(&groups)?;
            self.compile_node(ast, child, backward)?;
        }
        match max {
            None => {
                let slot = slot.ok_or_else(|| Error::syntax(0, "internal loop slot"))?;
                self.compile_star(ast, child, greedy, backward, &groups, slot)?;
            }
            Some(max_v) => {
                // Nested unrolling: every optional copy's split exits directly
                // to the end of the whole quantifier, not to the next copy.
                // Thus taking copy i requires taking all earlier copies and
                // flows into copy i+1's split, while skipping copy i skips all
                // remaining copies, exactly like nested `(?:a(?:a)?)?` (greedy)
                // or `(?:a(?:a)??)??` (lazy). After a completed copy the next
                // split tries the continuation first for lazy quantifiers and
                // another copy first for greedy ones, matching ECMAScript
                // without any counter state. The loop is iterative so large
                // bounds do not use the Rust stack; MAX_PROGRAM bounds work.
                if max_v > min {
                    let slot_val = slot.ok_or_else(|| Error::syntax(0, "internal loop slot"))?;
                    let mut split_pcs: Vec<(usize, usize)> = Vec::new();
                    let extra = max_v - min;
                    let mut k = 0u32;
                    while k < extra {
                        let split_pc = self.emit(Inst::new(Op::Split))?;
                        let body_pc = self.code.len();
                        self.emit_clear(&groups)?;
                        let mut save = Inst::new(Op::LoopSave);
                        save.x = slot_val;
                        self.emit(save)?;
                        self.compile_node(ast, child, backward)?;
                        let mut check = Inst::new(Op::LoopCheck);
                        check.x = slot_val;
                        // Success falls through to the next copy's split (or
                        // to the end of the quantifier for the last copy).
                        let after_check = Self::pc_value(self.code.len() + 1)?;
                        check.y = after_check;
                        self.emit(check)?;
                        split_pcs.push((split_pc, body_pc));
                        k += 1;
                    }
                    let after = Self::pc_value(self.code.len())?;
                    for (split_pc, body_pc) in split_pcs {
                        let body = Self::pc_value(body_pc)?;
                        if greedy {
                            self.patch_x(split_pc, body);
                            self.patch_y(split_pc, after);
                        } else {
                            self.patch_x(split_pc, after);
                            self.patch_y(split_pc, body);
                        }
                    }
                }
            }
        }
        Ok(())
    }

    fn compile_node(&mut self, ast: &Ast, id: NodeId, backward: bool) -> Result<(), Error> {
        match ast.node(id) {
            Node::Empty => {}
            Node::Char(r) => {
                let mut inst = Inst::new(Op::Char);
                inst.r = *r;
                inst.flags = u8::from(self.icase);
                self.emit(inst)?;
            }
            Node::Any => {
                self.emit(Inst::new(Op::Any))?;
            }
            Node::Class(cls) => {
                let mut inst = Inst::new(Op::Class);
                inst.cls = u32::try_from(*cls)
                    .map_err(|_| Error::syntax(0, "regular expression program is too large"))?;
                self.emit(inst)?;
            }
            Node::Assert(kind) => {
                let mut inst = Inst::new(Op::Assert);
                inst.flags = assert_flags(*kind);
                self.emit(inst)?;
            }
            Node::Backref(g) => {
                self.has_backref = true;
                if *g == 0 || *g > self.ngroups {
                    return Ok(());
                }
                let mut inst = Inst::new(Op::Backref);
                inst.g = u32::try_from(*g)
                    .map_err(|_| Error::syntax(0, "regular expression program is too large"))?;
                inst.flags = u8::from(self.icase);
                self.emit(inst)?;
            }
            Node::Concat(children) => {
                if backward {
                    for &child in children.iter().rev() {
                        self.compile_node(ast, child, backward)?;
                    }
                } else {
                    for &child in children {
                        self.compile_node(ast, child, backward)?;
                    }
                }
            }
            Node::Alt(children) => {
                if children.is_empty() {
                    return Ok(());
                }
                let mut ends = Vec::new();
                let n = children.len();
                for (i, &child) in children.iter().enumerate() {
                    let mut split_pc = None;
                    if i + 1 < n {
                        let pc = self.emit(Inst::new(Op::Split))?;
                        let here = Self::pc_value(self.code.len())?;
                        self.patch_x(pc, here);
                        split_pc = Some(pc);
                    }
                    self.compile_node(ast, child, backward)?;
                    if let Some(spc) = split_pc {
                        let jmp = self.emit(Inst::new(Op::Jmp))?;
                        let here = Self::pc_value(self.code.len())?;
                        self.patch_y(spc, here);
                        ends.push(jmp);
                    }
                }
                let end = Self::pc_value(self.code.len())?;
                for jmp in ends {
                    self.patch_x(jmp, end);
                }
            }
            Node::Group { index, child } => {
                if let Some(g) = index {
                    let gv = u32::try_from(*g)
                        .map_err(|_| Error::syntax(0, "regular expression program is too large"))?;
                    if backward {
                        let mut inst = Inst::new(Op::SaveEnd);
                        inst.g = gv;
                        self.emit(inst)?;
                        self.compile_node(ast, *child, backward)?;
                        let mut inst = Inst::new(Op::SaveStart);
                        inst.g = gv;
                        self.emit(inst)?;
                    } else {
                        let mut inst = Inst::new(Op::SaveStart);
                        inst.g = gv;
                        self.emit(inst)?;
                        self.compile_node(ast, *child, backward)?;
                        let mut inst = Inst::new(Op::SaveEnd);
                        inst.g = gv;
                        self.emit(inst)?;
                    }
                } else {
                    self.compile_node(ast, *child, backward)?;
                }
            }
            Node::Look { child, neg, behind } => {
                self.has_look = true;
                let mut inst = Inst::new(Op::Look);
                let mut flags = 0u8;
                if *neg {
                    flags |= 1;
                }
                if *behind {
                    flags |= 2;
                }
                inst.flags = flags;
                let look_pc = self.emit(inst)?;
                let sub_start = self.code.len();
                let sub_start_v = Self::pc_value(sub_start)?;
                self.compile_node(ast, *child, *behind)?;
                self.emit(Inst::new(Op::Accept))?;
                let after = Self::pc_value(self.code.len())?;
                self.patch_x(look_pc, sub_start_v);
                self.patch_y(look_pc, after);
            }
            Node::Quant {
                child,
                min,
                max,
                greedy,
            } => {
                self.compile_quant(ast, *child, *min, *max, *greedy, backward)?;
            }
        }
        Ok(())
    }
}

/// Compiles a parsed pattern.
pub(crate) fn compile(ast: Ast) -> Result<Compiled, Error> {
    let meta = meta::compute_meta(&ast);
    let caps_slots = ast.ngroups.saturating_mul(2);
    let mut compiler = Compiler {
        ngroups: ast.ngroups,
        icase: ast.flags.icase,
        caps_slots,
        num_loops: 0,
        code: Vec::new(),
        has_backref: false,
        has_look: false,
    };
    compiler.compile_node(&ast, ast.root, false)?;
    compiler.emit(Inst::new(Op::Accept))?;
    let num_regs = caps_slots.saturating_add(compiler.num_loops);
    let mut split_index = vec![u32::MAX; compiler.code.len()];
    let mut num_splits = 0usize;
    for (i, inst) in compiler.code.iter().enumerate() {
        if inst.op == Op::Split {
            if let Some(slot) = split_index.get_mut(i) {
                *slot = num_splits as u32;
            }
            num_splits += 1;
        }
    }
    // Failure memoisation is keyed only by (split pc, text position).
    // Therefore it is enabled only when future behaviour depends on nothing
    // else: no backreference reads capture state, and no lookaround observes
    // a sub-match. Bounded quantifiers are stateless nested unrolling (no
    // counter registers). Loop-progress slots are written by LoopSave before
    // the copy's child and read by LoopCheck at the end of that same copy, so
    // they do not add state to a split's future; captures are write-only.
    let use_memo = !compiler.has_backref && !compiler.has_look;
    Ok(Compiled {
        code: compiler.code,
        classes: ast.classes,
        ngroups: ast.ngroups,
        num_regs,
        flags: ast.flags,
        use_memo,
        split_index,
        num_splits,
        meta,
        names: ast.names,
    })
}
