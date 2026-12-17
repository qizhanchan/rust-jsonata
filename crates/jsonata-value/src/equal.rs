//! Deep equality with JSONata's number semantics.

use crate::number_cmp::compare_numbers;
use crate::store::Store;
use crate::value::Val;

/// Reports deep equality of two values.
///
/// Objects ignore key order, arrays are ordered, numbers compare by exact
/// numeric value, and a `Num` NaN is unequal to everything including itself.
pub fn equal(store: &Store, a: Val, b: Val) -> bool {
    match (a, b) {
        (Val::Undef, Val::Undef) => true,
        (Val::Null, Val::Null) => true,
        (Val::Bool(x), Val::Bool(y)) => x == y,
        (Val::Int(_) | Val::Num(_) | Val::Big(_), Val::Int(_) | Val::Num(_) | Val::Big(_)) => {
            if matches!(a, Val::Num(f) if f.is_nan()) || matches!(b, Val::Num(f) if f.is_nan()) {
                return false;
            }
            compare_numbers(store, a, b) == 0
        }
        (Val::Str(x), Val::Str(y)) => store.str_equal(x, y),
        (Val::Arr(x), Val::Arr(y)) => {
            let left = store.arr_vals(x);
            let right = store.arr_vals(y);
            if left.len() != right.len() {
                return false;
            }
            for (&lv, &rv) in left.iter().zip(right.iter()) {
                if !equal(store, lv, rv) {
                    return false;
                }
            }
            true
        }
        (Val::Obj(x), Val::Obj(y)) => {
            let left = store.obj_entries_at(x);
            let right = store.obj_entries_at(y);
            if left.len() != right.len() {
                return false;
            }
            for entry in left {
                let Some(other) = store.obj_get_str_at(y, entry.key) else {
                    return false;
                };
                if !equal(store, entry.val, other) {
                    return false;
                }
            }
            true
        }
        (Val::Func(x), Val::Func(y)) => x == y,
        _ => false,
    }
}

impl Store {
    /// Deep equality; see [`equal`].
    pub fn equal(&self, a: Val, b: Val) -> bool {
        equal(self, a, b)
    }
}
