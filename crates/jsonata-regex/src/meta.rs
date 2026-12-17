//! Static analysis of a parsed pattern: nullability, required literal prefix,
//! and the set of possible first bytes.

use crate::parser::{Ast, ClassItem, Node, NodeId};
use crate::utf8;

/// Prefilter metadata used by the search loop.
#[derive(Debug)]
pub(crate) struct Meta {
    pub(crate) has_prefix: bool,
    pub(crate) prefix: Vec<u8>,
    pub(crate) prefix_fail: Vec<usize>,
    pub(crate) start_bytes: [u8; 256],
    pub(crate) allowed: Vec<u8>,
    pub(crate) use_start_filter: bool,
}

/// Whether `node` can match the empty string.
pub(crate) fn calc_nullable(ast: &Ast, id: NodeId) -> bool {
    match ast.node(id) {
        Node::Empty | Node::Assert(_) | Node::Look { .. } | Node::Backref(_) => true,
        Node::Char(_) | Node::Any | Node::Class(_) => false,
        Node::Group { child, .. } => calc_nullable(ast, *child),
        Node::Concat(children) => children.iter().all(|&c| calc_nullable(ast, c)),
        Node::Alt(children) => children.iter().any(|&c| calc_nullable(ast, c)),
        Node::Quant {
            child, min, max, ..
        } => *min == 0 || *max == Some(0) || calc_nullable(ast, *child),
    }
}

fn is_zero_width(ast: &Ast, id: NodeId) -> bool {
    matches!(
        ast.node(id),
        Node::Empty | Node::Assert(_) | Node::Look { .. }
    )
}

/// Appends the node's text when it matches exactly that fixed text.
fn literal_exact(ast: &Ast, id: NodeId, out: &mut Vec<u8>) -> bool {
    match ast.node(id) {
        Node::Empty => true,
        Node::Char(r) => {
            utf8::push_wtf8(out, *r);
            true
        }
        Node::Group { child, .. } => literal_exact(ast, *child, out),
        Node::Concat(children) => {
            for &c in children {
                if !literal_exact(ast, c, out) {
                    return false;
                }
            }
            true
        }
        _ => false,
    }
}

fn prefix_of(ast: &Ast, id: NodeId, out: &mut Vec<u8>) {
    match ast.node(id) {
        Node::Char(r) => utf8::push_wtf8(out, *r),
        Node::Group { child, .. } => prefix_of(ast, *child, out),
        Node::Concat(children) => {
            for &child in children {
                if is_zero_width(ast, child) {
                    continue;
                }
                let before = out.len();
                if literal_exact(ast, child, out) {
                    continue;
                }
                out.truncate(before);
                prefix_of(ast, child, out);
                return;
            }
        }
        Node::Quant {
            child, min, max, ..
        } if *max != Some(0) && *min >= 1 && !calc_nullable(ast, *child) => {
            prefix_of(ast, *child, out);
        }
        _ => {}
    }
}

fn add_all_non_ascii(mask: &mut [u8; 256]) {
    for b in 0xC2u32..=0xF4u32 {
        if let Some(slot) = mask.get_mut(b as usize) {
            *slot = 1;
        }
    }
}

fn add_case_closure_bytes(r: u32, mask: &mut [u8; 256]) {
    if let Some(family) = utf8::fold_family(r) {
        for &member in family {
            if let Some(slot) = mask.get_mut(usize::from(utf8::first_byte(member))) {
                *slot = 1;
            }
        }
    }
    let mut stack = [0u32; 16];
    let mut len = 1usize;
    stack[0] = r;
    let mut seen = [0u32; 16];
    let mut seen_len = 0usize;
    while len > 0 {
        len -= 1;
        let c = stack[len];
        if seen[..seen_len].contains(&c) {
            continue;
        }
        if seen_len < seen.len() {
            seen[seen_len] = c;
            seen_len += 1;
        }
        if let Some(slot) = mask.get_mut(usize::from(utf8::first_byte(c))) {
            *slot = 1;
        }
        for next in [utf8::simple_lower(c), utf8::simple_upper(c)]
            .into_iter()
            .flatten()
        {
            if next != c && !seen[..seen_len].contains(&next) && len < stack.len() {
                stack[len] = next;
                len += 1;
            }
        }
    }
}

fn add_char_first_byte(r: u32, ast: &Ast, mask: &mut [u8; 256]) {
    if let Some(slot) = mask.get_mut(usize::from(utf8::first_byte(r))) {
        *slot = 1;
    }
    if !ast.flags.icase {
        return;
    }
    add_case_closure_bytes(r, mask);
    if ast.flags.unicode {
        // Some code points fold with non-ASCII code points whose inverse
        // simple mapping is not reachable through uppercase/lowercase alone
        // (for example k with U+212A Kelvin sign). Allow all non-ASCII lead
        // bytes so no valid start is skipped.
        add_all_non_ascii(mask);
    }
}

fn add_range_lead_bytes(lo: u32, hi: u32, mask: &mut [u8; 256]) {
    if hi < 0x80 {
        return;
    }
    let lo = lo.max(0x80);
    for b in 0xC2u32..=0xF4u32 {
        let (cp_min, cp_max) = if b <= 0xDF {
            let min = (b & 0x1F) << 6;
            (min, min + 63)
        } else if b <= 0xEF {
            let min = (b & 0x0F) << 12;
            (min, min + 4095)
        } else {
            let min = (b & 0x07) << 18;
            (min, min + 0x3FFFF)
        };
        if hi >= cp_min
            && lo <= cp_max
            && let Some(slot) = mask.get_mut(b as usize)
        {
            *slot = 1;
        }
    }
}

/// Whether `r` matches a character class.
pub(crate) fn class_matches(
    items: &[ClassItem],
    neg: bool,
    r: u32,
    icase: bool,
    unicode_mode: bool,
) -> bool {
    let mut matched = false;
    for item in items {
        matched = match *item {
            ClassItem::Range(lo, hi) => utf8::rune_in_range_fold(r, lo, hi, icase, unicode_mode),
            ClassItem::Digit => r >= u32::from(b'0') && r <= u32::from(b'9'),
            ClassItem::NotDigit => !(r >= u32::from(b'0') && r <= u32::from(b'9')),
            ClassItem::Space => utf8::is_space(r),
            ClassItem::NotSpace => !utf8::is_space(r),
            ClassItem::Word => utf8::is_word_rune(r, icase, unicode_mode),
            ClassItem::NotWord => !utf8::is_word_rune(r, icase, unicode_mode),
        };
        if matched {
            break;
        }
    }
    if neg { !matched } else { matched }
}

fn collect_class_first_bytes(ast: &Ast, cls: &crate::parser::Class, mask: &mut [u8; 256]) {
    let icase = ast.flags.icase;
    let unicode = ast.flags.unicode;
    for r in 0..128u32 {
        if class_matches(&cls.items, cls.neg, r, icase, unicode)
            && let Some(slot) = mask.get_mut(r as usize)
        {
            *slot = 1;
        }
    }
    if icase {
        add_all_non_ascii(mask);
        return;
    }
    if cls.neg {
        add_all_non_ascii(mask);
        return;
    }
    for item in &cls.items {
        match *item {
            ClassItem::Range(lo, hi) => add_range_lead_bytes(lo, hi, mask),
            ClassItem::Digit | ClassItem::Word => {}
            ClassItem::NotDigit | ClassItem::Space | ClassItem::NotSpace | ClassItem::NotWord => {
                add_all_non_ascii(mask);
            }
        }
    }
}

fn collect_first_bytes(ast: &Ast, id: NodeId, mask: &mut [u8; 256]) {
    match ast.node(id) {
        Node::Empty | Node::Assert(_) | Node::Look { .. } => {}
        Node::Char(r) => add_char_first_byte(*r, ast, mask),
        Node::Any => {
            for r in 0..128u32 {
                if (ast.flags.dotall || (r != 0x0A && r != 0x0D))
                    && let Some(slot) = mask.get_mut(r as usize)
                {
                    *slot = 1;
                }
            }
            add_all_non_ascii(mask);
        }
        Node::Class(class_id) => {
            if let Some(cls) = ast.classes.get(*class_id) {
                collect_class_first_bytes(ast, cls, mask);
            }
        }
        Node::Backref(_) => {
            for slot in mask.iter_mut() {
                *slot = 1;
            }
        }
        Node::Group { child, .. } => collect_first_bytes(ast, *child, mask),
        Node::Concat(children) => {
            for &child in children {
                collect_first_bytes(ast, child, mask);
                if !calc_nullable(ast, child) {
                    break;
                }
            }
        }
        Node::Alt(children) => {
            for &child in children {
                collect_first_bytes(ast, child, mask);
            }
        }
        Node::Quant { child, max, .. } => {
            if *max != Some(0) {
                collect_first_bytes(ast, *child, mask);
            }
        }
    }
}

fn build_failure(prefix: &[u8]) -> Vec<usize> {
    let mut fail = vec![0usize; prefix.len()];
    let mut k = 0usize;
    for i in 1..prefix.len() {
        let pi = prefix.get(i).copied().unwrap_or_default();
        while k > 0 && pi != prefix.get(k).copied().unwrap_or_default() {
            k = fail.get(k - 1).copied().unwrap_or(0);
        }
        if pi == prefix.get(k).copied().unwrap_or_default() {
            k += 1;
        }
        if let Some(slot) = fail.get_mut(i) {
            *slot = k;
        }
    }
    fail
}

/// Computes search metadata for a parsed pattern.
pub(crate) fn compute_meta(ast: &Ast) -> Meta {
    let nullable = calc_nullable(ast, ast.root);
    let mut prefix = Vec::new();
    if !ast.flags.icase {
        prefix_of(ast, ast.root, &mut prefix);
    }
    let has_prefix = !prefix.is_empty();
    let prefix_fail = if has_prefix {
        build_failure(&prefix)
    } else {
        Vec::new()
    };
    let mut start_bytes = [0u8; 256];
    collect_first_bytes(ast, ast.root, &mut start_bytes);
    let mut allowed = Vec::new();
    for (byte, &present) in start_bytes.iter().enumerate() {
        if present != 0 {
            allowed.push(byte as u8);
        }
    }
    let use_start_filter = !nullable;
    Meta {
        has_prefix,
        prefix,
        prefix_fail,
        start_bytes,
        allowed,
        use_start_filter,
    }
}
