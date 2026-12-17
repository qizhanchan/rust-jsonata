#![forbid(unsafe_code)]
//! JSONata lexer, parser, AST post-processing, signature parsing, and AST
//! export.
//!
//! [`parse`] turns a WTF-8 expression into an immutable, `Send + Sync`
//! [`Program`]. Nodes live in one flat vector, child lists are ranges into
//! shared pools, names are interned as dense [`Symbol`] ids, and literals are
//! decoded using `jsonata-value`'s number parser.
//!
//! The evaluator reads string-like data without allocating through
//! [`Program::text`], [`Program::symbol_bytes`], and
//! [`Program::node_list`]/[`Program::pair_list`]/[`Program::part_list`]/
//! [`Program::term_list`]/[`Program::stage_list`]. Text bytes are stored in
//! UTF-8 with lone surrogates in WTF-8 form.

mod ancestry;
mod ast;
mod builder;
mod error;
mod export;
mod lexer;
mod parser;
mod parser_ops;
mod process;
mod process_ops;
mod raw;
mod sig_match;
mod signature;
mod text;

pub use ast::{
    BinaryOp, Group, List, NO_NODE, NO_SIGNATURE, Node, NodeExtras, NodeFlags, NodeId, NodeKind,
    Pair, Part, Program, RegexFlags, SignatureId, Slot, SlotId, Stage, Symbol, TemplateOpen, Term,
    ValueLit,
};
pub use error::{Error, ErrorCode, ErrorValue};
pub use signature::{
    ArgMatch, ArgType, Param, ParamKind, Signature, SignatureError, SignatureErrorCode, TypeMask,
    ValidatedArg, ValidationCode, ValidationError, parse_signature,
};
pub use text::TextRef;

/// Parses and post-processes one JSONata expression.
///
/// Positions in errors and nodes are UTF-16 code unit offsets in `src`.
/// Nesting deeper than the parser limit returns [`ErrorCode::U1003`].
pub fn parse(src: &[u8]) -> Result<Program, Error> {
    let parsed = parser::Parser::new(src).parse()?;
    process::process_program(parsed)
}

#[cfg(test)]
mod hostile_tests;

#[cfg(test)]
pub(crate) fn parse_for_test(src: &[u8]) -> Result<Program, Error> {
    let parsed = parser::Parser::new(src).parse()?;
    process::process_program_for_test(parsed)
}

const _: fn() = || {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<Program>();
};
