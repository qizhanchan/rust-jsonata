//! Exact-decimal `$sum` of the decimal profile.

use jsonata_value::{Val, append_number};

use crate::bignum::{Decimal, SmallDec, decimal_add};
use crate::decimal_parse::parse_decimal;
use crate::err::{ErrorCode, Fault};
use crate::interp::Interp;

use super::arg_at;

fn decimal_from_val(interp: &mut Interp<'_>, v: Val) -> Option<Decimal> {
    match v {
        Val::Int(n) => {
            if n == 0 {
                return Some(Decimal::Zero);
            }
            let neg = n < 0;
            let mut mant = u128::from(n.unsigned_abs()) as i128;
            let mut exp = 0i64;
            while mant % 10 == 0 {
                mant /= 10;
                exp += 1;
            }
            Some(Decimal::Small(SmallDec { neg, mant, exp }))
        }
        Val::Num(f) => {
            if f.is_nan() {
                return Some(Decimal::NaN);
            }
            if f.is_infinite() {
                return Some(Decimal::Inf(f < 0.0));
            }
            if f == 0.0 {
                return Some(Decimal::Zero);
            }
            let mut buf = interp.tmp_bytes();
            buf.clear();
            append_number(interp.store, v, &mut buf);
            parse_decimal(&buf)
        }
        Val::Big(s) => {
            let bytes = interp.store.bytes(s);
            parse_decimal(bytes)
        }
        Val::Str(s) => {
            let bytes = interp.store.bytes(s);
            parse_decimal(bytes)
        }
        _ => None,
    }
}

impl Interp<'_> {
    pub(crate) fn fn_sum_decimal(&mut self, args: &[Val]) -> Result<Val, Fault> {
        let v = arg_at(args, 0);
        if v == Val::Undef {
            return Ok(Val::Int(0));
        }
        if !matches!(v, Val::Arr(_)) {
            return Ok(v);
        }
        let mut acc = Decimal::Zero;
        let cnt = self.store.arr_len(v);
        for i in 0..cnt {
            if i & 0x3FF == 0 {
                self.tick()?;
            }
            let elem = self.store.arr_at(v, i);
            let Some(d) = decimal_from_val(self, elem) else {
                let mut e = Fault::new(ErrorCode::D3030);
                e.value = self.to_error_value(elem);
                return Err(e);
            };
            let Some(next) = decimal_add(acc, d) else {
                return Err(self.wrap_store_error(jsonata_value::Error::limit(self.store.limit())));
            };
            acc = next;
        }
        let mut buf = self.tmp_bytes();
        buf.clear();
        acc.to_decimal_into(&mut buf);
        match acc {
            Decimal::NaN => Ok(Val::Num(f64::NAN)),
            Decimal::Inf(neg) => Ok(Val::Num(if neg {
                f64::NEG_INFINITY
            } else {
                f64::INFINITY
            })),
            Decimal::Zero => Ok(Val::Int(0)),
            _ => match jsonata_value::parse_number(self.store, &buf) {
                Ok(val) => Ok(val),
                Err(err) if err.code == jsonata_value::ErrorCode::Json => {
                    let mut e = Fault::new(ErrorCode::D3030);
                    e.value = self.to_error_value(v);
                    Err(e)
                }
                Err(err) => Err(self.wrap_store_error(err)),
            },
        }
    }
}
