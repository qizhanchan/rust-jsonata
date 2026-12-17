#![forbid(unsafe_code)]
//! Value representation, store, JSON codec, and numeric semantics for JSONata.
//!
//! [`Val`] is a copyable 16-byte handle. All payload bytes, arrays and objects
//! live in a [`Store`], which can share an immutable [`FrozenStore`] base
//! across threads. Numbers follow the exact-decimal rules in section 1 of `docs/behavior.md`.

mod array;
mod decode;
mod encode;
mod equal;
mod error;
mod f64dec;
mod frozen;
mod number;
mod number_cmp;
mod object;
mod store;
mod utf8;
mod value;

pub use decode::decode;
pub use encode::{encode, encode_pretty, encode_string};
pub use equal::equal;
pub use error::{Error, ErrorCode};
pub use frozen::FrozenStore;
pub use number::{
    add, append_number, append_number15, compare_numbers, div, from_f64, mul, neg, parse_number,
    rem, sub, to_f64,
};
pub use object::ObjBuilder;
pub use store::{DEFAULT_LIMIT, MAX_LIMIT, PoolSnapshot, Store, StoreMark};
pub use value::{ArrFlags, ArrId, Entry, FuncId, ObjId, Str, Val};
