//! JSON AST export matching `tools/gen-ast-golden.mjs`'s `clean()` shape.

use jsonata_value::{Store, Val, append_number, encode_string};

use crate::ast::{
    NO_NODE, NO_SIGNATURE, NodeFlags, NodeId, NodeKind, Pair, Part, Program, Stage, Symbol, Term,
    ValueLit,
};

struct Writer<'p, 'o> {
    prog: &'p Program,
    store: &'p Store,
    out: &'o mut Vec<u8>,
}

impl Writer<'_, '_> {
    fn key(&mut self, first: &mut bool, name: &str) {
        if !*first {
            self.out.push(b',');
        }
        *first = false;
        self.out.push(b'"');
        self.out.extend_from_slice(name.as_bytes());
        self.out.extend_from_slice(b"\":");
    }

    fn text(&mut self, bytes: &[u8]) {
        encode_string(self.out, bytes);
    }

    fn string_field(&mut self, first: &mut bool, name: &str, bytes: &[u8]) {
        self.key(first, name);
        self.text(bytes);
    }

    fn bool_field(&mut self, first: &mut bool, name: &str, value: bool) {
        if value {
            self.key(first, name);
            self.out.extend_from_slice(b"true");
        }
    }

    fn raw_int(&mut self, value: i64) {
        append_number(self.store, Val::Int(value), self.out);
    }

    fn position(&mut self, first: &mut bool, pos: Option<u32>) {
        if let Some(pos) = pos {
            self.key(first, "position");
            self.raw_int(i64::from(pos));
        }
    }

    fn symbol_bytes(&self, symbol: Symbol) -> &[u8] {
        self.prog.symbol_bytes(symbol)
    }

    fn node(&mut self, id: NodeId) {
        append_node(self.prog, id, self.store, self.out);
    }

    fn node_field(&mut self, first: &mut bool, name: &str, id: NodeId) {
        if id == NO_NODE {
            return;
        }
        self.key(first, name);
        self.node(id);
    }

    fn node_list_field(&mut self, first: &mut bool, name: &str, list: crate::ast::List) {
        self.key(first, name);
        self.out.push(b'[');
        let ids: Vec<NodeId> = self.prog.node_list(list).to_vec();
        for (i, id) in ids.into_iter().enumerate() {
            if i > 0 {
                self.out.push(b',');
            }
            self.node(id);
        }
        self.out.push(b']');
    }

    fn pairs_value(&mut self, list: crate::ast::List) {
        self.out.push(b'[');
        let pairs: Vec<Pair> = self.prog.pair_list(list).to_vec();
        for (i, pair) in pairs.into_iter().enumerate() {
            if i > 0 {
                self.out.push(b',');
            }
            self.out.push(b'[');
            self.node(pair.key);
            self.out.push(b',');
            self.node(pair.value);
            self.out.push(b']');
        }
        self.out.push(b']');
    }

    fn pair_list_field(&mut self, first: &mut bool, name: &str, list: crate::ast::List) {
        self.key(first, name);
        self.pairs_value(list);
    }

    fn part_list_field(&mut self, first: &mut bool, list: crate::ast::List) {
        self.key(first, "parts");
        self.out.push(b'[');
        let parts: Vec<Part> = self.prog.part_list(list).to_vec();
        for (i, part) in parts.into_iter().enumerate() {
            if i > 0 {
                self.out.push(b',');
            }
            match part {
                Part::Text(t) => {
                    let bytes = self.prog.text(t);
                    encode_string(self.out, bytes);
                }
                Part::Expression {
                    expression,
                    position,
                } => {
                    self.out.push(b'{');
                    let mut f = true;
                    self.key(&mut f, "expression");
                    self.node(expression);
                    self.position(&mut f, position);
                    self.out.push(b'}');
                }
            }
        }
        self.out.push(b']');
    }

    fn terms_field(&mut self, first: &mut bool, list: crate::ast::List) {
        self.key(first, "terms");
        self.out.push(b'[');
        let terms: Vec<Term> = self.prog.term_list(list).to_vec();
        for (i, term) in terms.into_iter().enumerate() {
            if i > 0 {
                self.out.push(b',');
            }
            self.out.push(b'{');
            let mut f = true;
            self.key(&mut f, "descending");
            self.out
                .extend_from_slice(if term.descending { b"true" } else { b"false" });
            self.key(&mut f, "expression");
            self.node(term.expression);
            self.out.push(b'}');
        }
        self.out.push(b']');
    }

    fn stages_field(&mut self, first: &mut bool, name: &str, list: crate::ast::List) {
        self.key(first, name);
        self.out.push(b'[');
        let stages: Vec<Stage> = self.prog.stage_list(list).to_vec();
        for (i, stage) in stages.into_iter().enumerate() {
            if i > 0 {
                self.out.push(b',');
            }
            self.out.push(b'{');
            let mut f = true;
            match stage {
                Stage::Filter {
                    expression,
                    position,
                } => {
                    self.string_field(&mut f, "type", b"filter");
                    self.position(&mut f, position);
                    self.key(&mut f, "expr");
                    self.node(expression);
                }
                Stage::Index { name, position } => {
                    self.string_field(&mut f, "type", b"index");
                    let bytes = self.symbol_bytes(name).to_vec();
                    self.string_field(&mut f, "value", &bytes);
                    self.position(&mut f, position);
                }
            }
            self.out.push(b'}');
        }
        self.out.push(b']');
    }

    fn extras(&mut self, id: NodeId, first: &mut bool) {
        let Some(extra) = self.prog.extras(id).copied() else {
            return;
        };
        if let Some(group) = extra.group {
            self.key(first, "group");
            self.out.push(b'{');
            let mut f = true;
            self.position(&mut f, group.position);
            self.pair_list_field(&mut f, "lhs", group.pairs);
            self.out.push(b'}');
        }
        if let Some(pred) = extra.predicate {
            self.stages_field(first, "predicate", pred);
        }
        if let Some(stages) = extra.stages {
            self.stages_field(first, "stages", stages);
        }
        if let Some(symbol) = extra.focus {
            let bytes = self.symbol_bytes(symbol).to_vec();
            self.string_field(first, "focus", &bytes);
        }
        if let Some(symbol) = extra.index {
            let bytes = self.symbol_bytes(symbol).to_vec();
            self.string_field(first, "index", &bytes);
        }
        self.bool_field(
            first,
            "keepSingletonArray",
            extra.flags.contains(NodeFlags::KEEP_SINGLETON_ARRAY),
        );
        self.bool_field(
            first,
            "keepArray",
            extra.flags.contains(NodeFlags::KEEP_ARRAY),
        );
        self.bool_field(
            first,
            "consarray",
            extra.flags.contains(NodeFlags::CONS_ARRAY),
        );
        self.bool_field(first, "tuple", extra.flags.contains(NodeFlags::TUPLE));
        self.bool_field(first, "thunk", extra.flags.contains(NodeFlags::THUNK));
    }
}

/// Normalizes a raw regex pattern to the string V8 exposes as
/// `RegExp.prototype.source`, matching line-terminator escaping with backslash
/// parity and slash escaping outside character classes.
pub(crate) fn normalize_regex_source(pattern: &[u8]) -> Vec<u8> {
    if pattern.is_empty() {
        return b"(?:)".to_vec();
    }
    let mut out = Vec::with_capacity(pattern.len());
    let mut i = 0usize;
    let mut in_class = false;
    while i < pattern.len() {
        let b = match pattern.get(i).copied() {
            Some(b) => b,
            None => break,
        };
        if b == b'\\' {
            let start = i;
            while pattern.get(i) == Some(&b'\\') {
                i += 1;
            }
            if let Some(slice) = pattern.get(start..i) {
                out.extend_from_slice(slice);
            }
            if i >= pattern.len() {
                break;
            }
            let escaped_odd = (i - start) % 2 == 1;
            i = push_source_char(pattern, i, escaped_odd, &mut in_class, &mut out);
        } else {
            i = push_source_char(pattern, i, false, &mut in_class, &mut out);
        }
    }
    out
}

fn push_source_char(
    pattern: &[u8],
    i: usize,
    escaped_odd: bool,
    in_class: &mut bool,
    out: &mut Vec<u8>,
) -> usize {
    let Some(&b) = pattern.get(i) else {
        return i;
    };
    let ls = b == 0xE2
        && pattern.get(i + 1) == Some(&0x80)
        && matches!(pattern.get(i + 2), Some(0xA8 | 0xA9));
    if ls {
        let ps = pattern.get(i + 2) == Some(&0xA9);
        if !escaped_odd {
            out.push(b'\\');
        }
        out.extend_from_slice(if ps { b"u2029" } else { b"u2028" });
        return i + 3;
    }
    match b {
        b'\n' => {
            if !escaped_odd {
                out.push(b'\\');
            }
            out.push(b'n');
            i + 1
        }
        b'\r' => {
            if !escaped_odd {
                out.push(b'\\');
            }
            out.push(b'r');
            i + 1
        }
        b'/' => {
            if !*in_class && !escaped_odd {
                out.push(b'\\');
            }
            out.push(b'/');
            i + 1
        }
        b'[' => {
            if !*in_class && !escaped_odd {
                *in_class = true;
            }
            out.push(b'[');
            i + 1
        }
        b']' => {
            if *in_class && !escaped_odd {
                *in_class = false;
            }
            out.push(b']');
            i + 1
        }
        _ => {
            out.push(b);
            i + 1
        }
    }
}

pub(crate) fn write_ast(prog: &Program, out: &mut Vec<u8>) {
    let store = Store::new(0);
    append_node(prog, prog.root(), &store, out);
}

fn append_node(prog: &Program, id: NodeId, store: &Store, out: &mut Vec<u8>) {
    stacker::maybe_grow(64 * 1024, 1024 * 1024, || {
        append_node_inner(prog, id, store, out);
    });
}

fn append_node_inner(prog: &Program, id: NodeId, store: &Store, out: &mut Vec<u8>) {
    let Some(node) = prog.node(id) else {
        out.extend_from_slice(b"null");
        return;
    };
    let mut w = Writer { prog, store, out };
    w.out.push(b'{');
    let mut first = true;
    let type_name = match node.kind {
        NodeKind::Name { .. } => "name",
        NodeKind::Variable { .. } => "variable",
        NodeKind::String { .. } => "string",
        NodeKind::Int(_) | NodeKind::Num(_) | NodeKind::Big(_) => "number",
        NodeKind::Value(_) => "value",
        NodeKind::Regex { .. } => "regex",
        NodeKind::Wildcard => "wildcard",
        NodeKind::Descendant => "descendant",
        NodeKind::Parent { .. } => "parent",
        NodeKind::Binary { .. } => "binary",
        NodeKind::Bind { .. } => "bind",
        NodeKind::Apply { .. } => "apply",
        NodeKind::Negate { .. } | NodeKind::Array { .. } | NodeKind::Object { .. } => "unary",
        NodeKind::Block { .. } => "block",
        NodeKind::Function { .. } => "function",
        NodeKind::Partial { .. } => "partial",
        NodeKind::Placeholder => "operator",
        NodeKind::Lambda { .. } => "lambda",
        NodeKind::Condition { .. } => "condition",
        NodeKind::Transform { .. } => "transform",
        NodeKind::Template { .. } => "template",
        NodeKind::Path { .. } => "path",
        NodeKind::Sort { .. } => "sort",
    };
    w.string_field(&mut first, "type", type_name.as_bytes());
    match node.kind {
        NodeKind::Name { symbol } => {
            let bytes = w.symbol_bytes(symbol).to_vec();
            w.string_field(&mut first, "value", &bytes);
        }
        NodeKind::Variable { symbol } => {
            let bytes = w.symbol_bytes(symbol).to_vec();
            w.string_field(&mut first, "value", &bytes);
        }
        NodeKind::String { text } => {
            let bytes = w.prog.text(text).to_vec();
            w.string_field(&mut first, "value", &bytes);
        }
        NodeKind::Int(v) => {
            w.key(&mut first, "value");
            w.raw_int(v);
        }
        NodeKind::Num(v) => {
            w.key(&mut first, "value");
            append_number(w.store, Val::Num(v), w.out);
        }
        NodeKind::Big(t) => {
            w.key(&mut first, "value");
            let bytes = w.prog.text(t).to_vec();
            w.out.extend_from_slice(&bytes);
        }
        NodeKind::Value(ValueLit::Bool(b)) => {
            w.key(&mut first, "value");
            w.out.extend_from_slice(if b { b"true" } else { b"false" });
        }
        NodeKind::Value(ValueLit::Null) => {
            w.key(&mut first, "value");
            w.out.extend_from_slice(b"null");
        }
        NodeKind::Regex { pattern, flags } => {
            w.key(&mut first, "value");
            w.out.extend_from_slice(b"{");
            let mut f = true;
            let bytes = normalize_regex_source(w.prog.text(pattern));
            w.string_field(&mut f, "regex", &bytes);
            w.string_field(&mut f, "flags", flags.as_bytes());
            w.out.extend_from_slice(b"}");
        }
        NodeKind::Wildcard => w.string_field(&mut first, "value", b"*"),
        NodeKind::Descendant => w.string_field(&mut first, "value", b"**"),
        NodeKind::Binary { op, .. } => {
            w.string_field(&mut first, "value", op.as_str().as_bytes());
        }
        NodeKind::Bind { .. } => w.string_field(&mut first, "value", b":="),
        NodeKind::Apply { .. } => w.string_field(&mut first, "value", b"~>"),
        NodeKind::Negate { .. } => w.string_field(&mut first, "value", b"-"),
        NodeKind::Array { .. } => w.string_field(&mut first, "value", b"["),
        NodeKind::Object { .. } => w.string_field(&mut first, "value", b"{"),
        NodeKind::Function { .. } | NodeKind::Partial { .. } => {
            w.string_field(&mut first, "value", b"(");
        }
        NodeKind::Placeholder => w.string_field(&mut first, "value", b"?"),
        NodeKind::Template { open, .. } => {
            w.string_field(&mut first, "value", open.open_bytes());
        }
        NodeKind::Parent { slot } => {
            if let Some(slot) = prog.slot(slot).copied() {
                w.key(&mut first, "slot");
                w.out.extend_from_slice(b"{");
                let mut f = true;
                let label = w.symbol_bytes(slot.label).to_vec();
                w.string_field(&mut f, "label", &label);
                w.key(&mut f, "level");
                w.raw_int(i64::from(slot.level));
                w.key(&mut f, "index");
                w.raw_int(i64::from(slot.index));
                w.out.extend_from_slice(b"}");
            }
        }
        _ => {}
    }
    w.position(&mut first, node.position);
    match node.kind {
        NodeKind::Binary { lhs, rhs, .. }
        | NodeKind::Bind { lhs, rhs }
        | NodeKind::Apply { lhs, rhs } => {
            w.node_field(&mut first, "lhs", lhs);
            w.node_field(&mut first, "rhs", rhs);
        }
        NodeKind::Negate { expr } => {
            w.node_field(&mut first, "expression", expr);
        }
        NodeKind::Array { items } => {
            w.node_list_field(&mut first, "expressions", items);
        }
        NodeKind::Object { pairs } => {
            w.pair_list_field(&mut first, "lhs", pairs);
        }
        NodeKind::Block { expressions } => {
            w.node_list_field(&mut first, "expressions", expressions);
        }
        NodeKind::Function {
            procedure,
            arguments,
        }
        | NodeKind::Partial {
            procedure,
            arguments,
        } => {
            w.node_list_field(&mut first, "arguments", arguments);
            w.node_field(&mut first, "procedure", procedure);
        }
        NodeKind::Lambda { arguments, body } => {
            w.node_list_field(&mut first, "arguments", arguments);
            w.node_field(&mut first, "body", body);
            if let Some(signature) = prog
                .extras(id)
                .and_then(|extra| extra.signature)
                .filter(|sig| *sig != NO_SIGNATURE)
                && let Some(sig) = prog.signature(signature)
            {
                let bytes = sig.definition().to_vec();
                w.string_field(&mut first, "signature", &bytes);
            }
        }
        NodeKind::Condition {
            condition,
            then,
            otherwise,
        } => {
            w.node_field(&mut first, "condition", condition);
            w.node_field(&mut first, "then", then);
            w.node_field(&mut first, "else", otherwise);
        }
        NodeKind::Transform {
            pattern,
            update,
            delete,
        } => {
            w.node_field(&mut first, "pattern", pattern);
            w.node_field(&mut first, "update", update);
            w.node_field(&mut first, "delete", delete);
        }
        NodeKind::Template { parts, .. } => {
            w.part_list_field(&mut first, parts);
        }
        NodeKind::Path { steps } => {
            w.node_list_field(&mut first, "steps", steps);
        }
        NodeKind::Sort { terms } => {
            w.terms_field(&mut first, terms);
        }
        _ => {}
    }
    w.extras(id, &mut first);
    w.out.push(b'}');
}

#[cfg(test)]
mod tests {
    use super::normalize_regex_source;

    #[test]
    fn regex_source_line_terminators_and_backslash_parity() {
        let terms: [(&[u8], &[u8]); 4] = [
            (b"\n", b"n"),
            (b"\r", b"r"),
            (&[0xE2, 0x80, 0xA8], b"u2028"),
            (&[0xE2, 0x80, 0xA9], b"u2029"),
        ];
        for (term, suffix) in terms {
            for bs in 0..=3usize {
                for in_class in [false, true] {
                    let raw = make_pattern(b"a", bs, term, b"b", in_class);
                    let out_backslashes = if bs % 2 == 0 { bs + 1 } else { bs };
                    let expected = make_expected(b"a", out_backslashes, suffix, b"b", in_class);
                    assert_eq!(
                        normalize_regex_source(&raw),
                        expected,
                        "raw={raw:?} bs={bs} in_class={in_class}"
                    );
                }
            }
        }
    }

    fn make_pattern(a: &[u8], bs: usize, mid: &[u8], b: &[u8], class: bool) -> Vec<u8> {
        let mut raw = Vec::new();
        if class {
            raw.push(b'[');
        }
        raw.extend_from_slice(a);
        raw.extend(std::iter::repeat_n(b'\\', bs));
        raw.extend_from_slice(mid);
        raw.extend_from_slice(b);
        if class {
            raw.push(b']');
        }
        raw
    }

    fn make_expected(a: &[u8], bs: usize, suffix: &[u8], b: &[u8], class: bool) -> Vec<u8> {
        let mut out = Vec::new();
        if class {
            out.push(b'[');
        }
        out.extend_from_slice(a);
        out.extend(std::iter::repeat_n(b'\\', bs));
        out.extend_from_slice(suffix);
        out.extend_from_slice(b);
        if class {
            out.push(b']');
        }
        out
    }

    #[test]
    fn regex_source_slashes_and_empty_looking_patterns() {
        let cases: [(&[u8], &[u8]); 12] = [
            (b"a(b/c)d", b"a(b\\/c)d"),
            (b"[a/b]", b"[a/b]"),
            (b"[a\\/b]", b"[a\\/b]"),
            (b"[a\\\\/b]", b"[a\\\\/b]"),
            (b"[/]", b"[/]"),
            (b"[a\\]b/c]", b"[a\\]b/c]"),
            (b"[a\\\\]b/c", b"[a\\\\]b\\/c"),
            (b"a\\\\/b", b"a\\\\\\/b"),
            (b"\\/", b"\\/"),
            (b"", b"(?:)"),
            (b"[]", b"[]"),
            (b"[^]", b"[^]"),
        ];
        for (raw, expected) in cases {
            assert_eq!(normalize_regex_source(raw), expected, "raw={raw:?}");
        }
    }
}
