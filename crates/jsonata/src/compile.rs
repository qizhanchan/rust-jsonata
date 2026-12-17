//! Compiled expression: parser program plus precompiled regex literals.

use jsonata_parser::{NodeKind, Program, TextRef};
use jsonata_regex::Regex;

use crate::err::{ErrorCode, ErrorValue, Fault};

/// A parsed program with its regex literals compiled once.
pub(crate) struct LiteralRef {
    pub(crate) node: u32,
    pub(crate) text: TextRef,
    pub(crate) big: bool,
}

pub(crate) struct Compiled {
    pub(crate) program: Program,
    pub(crate) regexes: Vec<Regex>,
    pub(crate) regex_by_node: Vec<u32>,
    pub(crate) global_refs: Vec<Vec<u8>>,
    pub(crate) literals: Vec<LiteralRef>,
    pub(crate) id: u32,
}

impl Compiled {
    pub(crate) fn new(program: Program, id: u32) -> Result<Self, Fault> {
        let node_count = program.nodes().len();
        let mut regex_by_node = vec![u32::MAX; node_count];
        let mut regexes = Vec::new();
        for (index, node) in program.nodes().iter().enumerate() {
            if let NodeKind::Regex { pattern, flags } = node.kind {
                let pat = program.text(pattern);
                let flag_bytes = flags.as_bytes();
                let compiled = Regex::new(pat, flag_bytes).map_err(|err| {
                    Fault::compile(ErrorCode::S0300, node.position)
                        .with_value(ErrorValue::String(pat.to_vec()))
                        .with_raw_message(err.message().as_bytes().to_vec())
                })?;
                let slot = regexes.len() as u32;
                regexes.push(compiled);
                if let Some(cell) = regex_by_node.get_mut(index) {
                    *cell = slot;
                }
            }
        }
        let global_refs = crate::globals::collect_global_refs(&program);
        let mut literals = Vec::new();
        for (index, node) in program.nodes().iter().enumerate() {
            match node.kind {
                NodeKind::String { text } => literals.push(LiteralRef {
                    node: index as u32,
                    text,
                    big: false,
                }),
                NodeKind::Big(text) => literals.push(LiteralRef {
                    node: index as u32,
                    text,
                    big: true,
                }),
                _ => {}
            }
        }
        Ok(Compiled {
            program,
            regexes,
            regex_by_node,
            global_refs,
            literals,
            id,
        })
    }

    pub(crate) fn estimate_bytes(&self) -> usize {
        self.program
            .nodes()
            .len()
            .saturating_mul(96)
            .saturating_add(self.program.symbol_count().saturating_mul(32))
            .saturating_add(self.regexes.len().saturating_mul(128))
    }
}
