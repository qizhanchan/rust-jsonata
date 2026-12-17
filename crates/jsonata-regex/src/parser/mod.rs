//! Parser for ECMAScript regular expressions (with Annex B leniency).

use std::collections::HashMap;

use crate::error::Error;
use crate::utf8;

mod escape;

/// Maximum group nesting depth.
const MAX_PARSE_DEPTH: usize = 200;

/// Flags controlling matching.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Flags {
    pub(crate) icase: bool,
    pub(crate) multiline: bool,
    pub(crate) dotall: bool,
    pub(crate) unicode: bool,
    pub(crate) sticky: bool,
}

/// Identifier of a node in the AST arena.
pub(crate) type NodeId = usize;

/// Assertion kinds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AssertKind {
    Start,
    End,
    WordBoundary,
    NotWordBoundary,
}

/// A classification item inside a character class.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ClassItem {
    Range(u32, u32),
    Digit,
    NotDigit,
    Space,
    NotSpace,
    Word,
    NotWord,
}

/// Character class.
#[derive(Debug, Clone)]
pub(crate) struct Class {
    pub(crate) neg: bool,
    pub(crate) items: Vec<ClassItem>,
}

/// AST node.
#[derive(Debug, Clone)]
pub(crate) enum Node {
    Empty,
    Char(u32),
    Any,
    Class(usize),
    Assert(AssertKind),
    Backref(usize),
    Concat(Vec<NodeId>),
    Alt(Vec<NodeId>),
    Group {
        index: Option<usize>,
        child: NodeId,
    },
    Look {
        child: NodeId,
        neg: bool,
        behind: bool,
    },
    Quant {
        child: NodeId,
        min: u32,
        max: Option<u32>,
        greedy: bool,
    },
}

/// Parsed pattern.
#[derive(Debug)]
pub(crate) struct Ast {
    pub(crate) nodes: Vec<Node>,
    pub(crate) classes: Vec<Class>,
    pub(crate) root: NodeId,
    pub(crate) ngroups: usize,
    pub(crate) names: HashMap<Vec<u8>, usize>,
    pub(crate) flags: Flags,
}

impl Ast {
    pub(crate) fn node(&self, id: NodeId) -> &Node {
        match self.nodes.get(id) {
            Some(n) => n,
            None => &Node::Empty,
        }
    }
}

struct Parser<'a> {
    src: &'a [u8],
    i: usize,
    nodes: Vec<Node>,
    classes: Vec<Class>,
    ngroups: usize,
    total_groups: usize,
    has_named: bool,
    names: HashMap<Vec<u8>, usize>,
    depth: usize,
    flags: Flags,
}

fn is_ascii_digit(c: u8) -> bool {
    c.is_ascii_digit()
}

fn is_hex_digit(c: u8) -> bool {
    c.is_ascii_hexdigit()
}

fn hex_val(c: u8) -> u32 {
    match c {
        b'0'..=b'9' => u32::from(c - b'0'),
        b'a'..=b'f' => u32::from(c - b'a') + 10,
        _ => u32::from(c - b'A') + 10,
    }
}

fn is_word_byte(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

impl<'a> Parser<'a> {
    fn err(&self, msg: &'static str) -> Error {
        Error::syntax(self.i.min(self.src.len()), msg)
    }

    fn err_at(&self, offset: usize, msg: &'static str) -> Error {
        Error::syntax(offset, msg)
    }

    fn add(&mut self, node: Node) -> NodeId {
        let id = self.nodes.len();
        self.nodes.push(node);
        id
    }

    fn at_end(&self) -> bool {
        self.i >= self.src.len()
    }

    fn peek(&self) -> Option<u8> {
        self.src.get(self.i).copied()
    }

    fn next_rune(&mut self) -> u32 {
        if self.at_end() {
            return utf8::REPLACEMENT;
        }
        let (r, size) = utf8::decode(self.src, self.i);
        self.i = self.i.saturating_add(size.max(1));
        r
    }

    fn parse_group(&mut self) -> Result<NodeId, Error> {
        let mut capture: Option<usize> = None;
        let mut look: Option<(bool, bool)> = None;
        if self.peek() == Some(b'?') {
            self.i += 1;
            if self.at_end() {
                return Err(self.err("unterminated group"));
            }
            let c = self.src.get(self.i).copied().unwrap_or_default();
            match c {
                b':' => self.i += 1,
                b'=' => {
                    self.i += 1;
                    look = Some((false, false));
                }
                b'!' => {
                    self.i += 1;
                    look = Some((true, false));
                }
                b'<' => {
                    self.i += 1;
                    if self.at_end() {
                        return Err(self.err("unterminated group"));
                    }
                    let c2 = self.src.get(self.i).copied().unwrap_or_default();
                    match c2 {
                        b'=' => {
                            self.i += 1;
                            look = Some((false, true));
                        }
                        b'!' => {
                            self.i += 1;
                            look = Some((true, true));
                        }
                        _ => {
                            let start = self.i;
                            while let Some(ch) = self.peek() {
                                if ch == b'>' {
                                    break;
                                }
                                if !(is_word_byte(ch) || ch == b'$') {
                                    return Err(self.err("invalid group name"));
                                }
                                self.i += 1;
                            }
                            if self.at_end() || self.i == start {
                                return Err(self.err("invalid group name"));
                            }
                            let name = self.src[start..self.i].to_vec();
                            self.i += 1;
                            self.ngroups += 1;
                            let g = self.ngroups;
                            if self.names.contains_key(&name) {
                                return Err(self.err("duplicate group name"));
                            }
                            self.names.insert(name, g);
                            capture = Some(g);
                        }
                    }
                }
                _ => return Err(self.err("invalid group")),
            }
        } else {
            self.ngroups += 1;
            capture = Some(self.ngroups);
        }
        self.depth += 1;
        if self.depth > MAX_PARSE_DEPTH {
            return Err(self.err("pattern is too deeply nested"));
        }
        let child = self.parse_disjunction()?;
        self.depth -= 1;
        if self.at_end() || self.peek() != Some(b')') {
            return Err(self.err("unterminated group"));
        }
        self.i += 1;
        if let Some((neg, behind)) = look {
            Ok(self.add(Node::Look { child, neg, behind }))
        } else {
            Ok(self.add(Node::Group {
                index: capture,
                child,
            }))
        }
    }

    fn parse_brace_quant(
        &mut self,
        out_min: &mut u32,
        out_max: &mut Option<u32>,
    ) -> Result<bool, Error> {
        let save = self.i;
        self.i += 1;
        if !matches!(self.peek(), Some(c) if is_ascii_digit(c)) {
            self.i = save;
            return Ok(false);
        }
        let mut v: u64 = 0;
        while let Some(c) = self.peek() {
            if !is_ascii_digit(c) {
                break;
            }
            v = v.saturating_mul(10).saturating_add(u64::from(c - b'0'));
            if v > 100_000_000 {
                return Err(self.err_at(save, "quantifier too large"));
            }
            self.i += 1;
        }
        let min = v as u32;
        let mut max = Some(min);
        if self.peek() == Some(b',') {
            self.i += 1;
            if self.peek() == Some(b'}') {
                max = None;
            } else if matches!(self.peek(), Some(c) if is_ascii_digit(c)) {
                let mut v2: u64 = 0;
                while let Some(c) = self.peek() {
                    if !is_ascii_digit(c) {
                        break;
                    }
                    v2 = v2.saturating_mul(10).saturating_add(u64::from(c - b'0'));
                    if v2 > 100_000_000 {
                        return Err(self.err_at(save, "quantifier too large"));
                    }
                    self.i += 1;
                }
                max = Some(v2 as u32);
            } else {
                self.i = save;
                return Ok(false);
            }
        }
        if self.peek() != Some(b'}') {
            self.i = save;
            return Ok(false);
        }
        self.i += 1;
        if let Some(m) = max
            && m < min
        {
            return Err(self.err_at(save, "numbers out of order in quantifier"));
        }
        *out_min = min;
        *out_max = max;
        Ok(true)
    }

    fn parse_term(&mut self) -> Result<NodeId, Error> {
        if self.at_end() {
            return Err(self.err("unexpected end of pattern"));
        }
        let c = self.src.get(self.i).copied().unwrap_or_default();
        let mut atom = match c {
            b'^' => {
                self.i += 1;
                self.add(Node::Assert(AssertKind::Start))
            }
            b'$' => {
                self.i += 1;
                self.add(Node::Assert(AssertKind::End))
            }
            b'.' => {
                self.i += 1;
                self.add(Node::Any)
            }
            b'[' => {
                self.i += 1;
                let idx = self.parse_class()?;
                self.add(Node::Class(idx))
            }
            b'(' => {
                self.i += 1;
                self.parse_group()?
            }
            b'\\' => {
                self.i += 1;
                self.parse_escape_atom()?
            }
            b'*' | b'+' | b'?' => return Err(self.err("nothing to repeat")),
            b']' if self.flags.unicode => return Err(self.err("lone quantifier bracket")),
            b')' | b'|' => return Err(self.err("unexpected token")),
            b'{' => {
                if self.flags.unicode {
                    return Err(self.err("incomplete quantifier"));
                }
                let save = self.i;
                let mut qmin = 0;
                let mut qmax = None;
                if self.parse_brace_quant(&mut qmin, &mut qmax)? {
                    return Err(self.err_at(save, "nothing to repeat"));
                }
                self.i = save;
                let r = self.next_rune();
                self.add(Node::Char(r))
            }
            _ => {
                let r = self.next_rune();
                self.add(Node::Char(r))
            }
        };
        if !self.at_end() {
            let qc = self.src.get(self.i).copied().unwrap_or_default();
            let mut has_q = false;
            let mut qmin = 1u32;
            let mut qmax = Some(1u32);
            match qc {
                b'*' => {
                    self.i += 1;
                    qmin = 0;
                    qmax = None;
                    has_q = true;
                }
                b'+' => {
                    self.i += 1;
                    qmin = 1;
                    qmax = None;
                    has_q = true;
                }
                b'?' => {
                    self.i += 1;
                    qmin = 0;
                    qmax = Some(1);
                    has_q = true;
                }
                b'{' => {
                    if self.parse_brace_quant(&mut qmin, &mut qmax)? {
                        has_q = true;
                    } else if self.flags.unicode {
                        return Err(self.err("incomplete quantifier"));
                    }
                }
                _ => {}
            }
            if has_q {
                let node = self.node_at(atom);
                match node {
                    Node::Assert(_) => return Err(self.err("nothing to repeat")),
                    Node::Look { behind, .. } if *behind || self.flags.unicode => {
                        return Err(self.err("invalid quantifier on assertion"));
                    }
                    _ => {}
                }
                let mut greedy = true;
                if self.peek() == Some(b'?') {
                    self.i += 1;
                    greedy = false;
                }
                // A second quantifier immediately after is an error.
                if let Some(nc) = self.peek() {
                    if matches!(nc, b'*' | b'+' | b'?') {
                        return Err(self.err("nothing to repeat"));
                    }
                    if nc == b'{' {
                        let mut m = 0;
                        let mut x = None;
                        if self.parse_brace_quant(&mut m, &mut x)? {
                            return Err(self.err("nothing to repeat"));
                        }
                    }
                }
                atom = self.add(Node::Quant {
                    child: atom,
                    min: qmin,
                    max: qmax,
                    greedy,
                });
            }
        }
        Ok(atom)
    }

    fn node_at(&self, id: NodeId) -> &Node {
        self.nodes.get(id).unwrap_or(&Node::Empty)
    }

    fn parse_alternative(&mut self) -> Result<NodeId, Error> {
        let mut terms = Vec::new();
        loop {
            if self.at_end() {
                break;
            }
            let c = self.src.get(self.i).copied().unwrap_or_default();
            if c == b'|' || c == b')' {
                break;
            }
            terms.push(self.parse_term()?);
        }
        Ok(match terms.len() {
            0 => self.add(Node::Empty),
            1 => terms.first().copied().unwrap_or(0),
            _ => self.add(Node::Concat(terms)),
        })
    }

    fn parse_disjunction(&mut self) -> Result<NodeId, Error> {
        let mut alts = Vec::new();
        loop {
            alts.push(self.parse_alternative()?);
            if self.peek() == Some(b'|') {
                self.i += 1;
            } else {
                break;
            }
        }
        Ok(match alts.len() {
            1 => alts.first().copied().unwrap_or(0),
            _ => self.add(Node::Alt(alts)),
        })
    }
}

fn parse_flags(flags: &[u8]) -> Result<Flags, Error> {
    let mut f = Flags::default();
    for (idx, &c) in flags.iter().enumerate() {
        match c {
            b'i' => f.icase = true,
            b'm' => f.multiline = true,
            b's' => f.dotall = true,
            b'u' => f.unicode = true,
            b'g' => {}
            b'y' => f.sticky = true,
            _ => return Err(Error::syntax(idx, "invalid regular expression flag")),
        }
    }
    Ok(f)
}

/// Pre-scans the pattern for the total number of capturing groups and whether
/// any of them is named. Forward backreferences need the total before parsing.
fn scan_groups(src: &[u8]) -> (usize, bool) {
    let mut n = 0usize;
    let mut has_named = false;
    let mut i = 0usize;
    while i < src.len() {
        let c = match src.get(i) {
            Some(&c) => c,
            None => break,
        };
        if c == b'\\' {
            i = i.saturating_add(2);
            continue;
        }
        if c == b'[' {
            i += 1;
            while i < src.len() {
                let ch = match src.get(i) {
                    Some(&ch) => ch,
                    None => break,
                };
                if ch == b'\\' {
                    i = i.saturating_add(2);
                } else if ch == b']' {
                    i += 1;
                    break;
                } else {
                    i += 1;
                }
            }
            continue;
        }
        if c == b'(' {
            if matches!(src.get(i + 1), Some(&b'?')) {
                if let Some(&c2) = src.get(i + 2) {
                    if c2 == b'<' {
                        if matches!(src.get(i + 3), Some(&x) if x != b'=' && x != b'!') {
                            n += 1;
                            has_named = true;
                        }
                    } else if c2 != b':' && c2 != b'=' && c2 != b'!' {
                        n += 1;
                    }
                }
            } else {
                n += 1;
            }
        }
        i += 1;
    }
    (n, has_named)
}

/// Parses a pattern and flags into an AST.
pub(crate) fn parse_pattern(pattern: &[u8], flags: &[u8]) -> Result<Ast, Error> {
    let f = parse_flags(flags)?;
    let (total, has_named) = scan_groups(pattern);
    let mut p = Parser {
        src: pattern,
        i: 0,
        nodes: Vec::new(),
        classes: Vec::new(),
        ngroups: 0,
        total_groups: total,
        has_named,
        names: HashMap::new(),
        depth: 0,
        flags: f,
    };
    let root = p.parse_disjunction()?;
    if !p.at_end() {
        return Err(p.err("unmatched ')'"));
    }
    Ok(Ast {
        nodes: p.nodes,
        classes: p.classes,
        root,
        ngroups: p.ngroups,
        names: p.names,
        flags: f,
    })
}
