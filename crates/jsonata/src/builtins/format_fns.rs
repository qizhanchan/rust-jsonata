//! Formatting, parsing and date/time built-ins.

use std::sync::OnceLock;

use jsonata_format::{NumberOptions, NumberPicture};
use jsonata_value::{Val, to_f64};

use crate::err::{ErrorCode, ErrorValue, Fault};
use crate::interp::Interp;

use super::arg_at;

fn default_number_options() -> &'static NumberOptions {
    static OPTS: OnceLock<NumberOptions> = OnceLock::new();
    OPTS.get_or_init(NumberOptions::default)
}

impl Interp<'_> {
    fn wrap_format_error(&self, err: jsonata_format::Error) -> Fault {
        let code = ErrorCode::parse(err.code).unwrap_or(ErrorCode::D3137);
        let mut e = Fault::new(code);
        if !err.value.is_empty() {
            e.value = Some(ErrorValue::String(err.value));
        }
        e
    }

    pub(crate) fn fn_format_number(&mut self, args: &[Val]) -> Result<Val, Fault> {
        let value_arg = arg_at(args, 0);
        if value_arg == Val::Undef {
            return Ok(Val::Undef);
        }
        let mut pic = self.tmp_bytes();
        pic.clear();
        if let Val::Str(s) = arg_at(args, 1) {
            pic.extend_from_slice(self.store.bytes(s));
        }
        let opt_val = arg_at(args, 2);
        let mut custom: Option<NumberOptions> = None;
        if let Val::Obj(id) = opt_val {
            let cnt = self.store.obj_len_at(id);
            if cnt > 0 {
                let mut opts = NumberOptions::default();
                for i in 0..cnt {
                    let Some(e) = self.store.obj_entry(opt_val, i).copied() else {
                        continue;
                    };
                    let Val::Str(sv) = e.val else {
                        continue;
                    };
                    let key = self.store.bytes(e.key).to_vec();
                    let val = String::from_utf8_lossy(self.store.bytes(sv)).into_owned();
                    match key.as_slice() {
                        b"decimal-separator" => opts.decimal_separator = val,
                        b"grouping-separator" => opts.grouping_separator = val,
                        b"exponent-separator" => opts.exponent_separator = val,
                        b"infinity" => opts.infinity = val,
                        b"minus-sign" => opts.minus_sign = val,
                        b"NaN" => opts.nan = val,
                        b"percent" => opts.percent = val,
                        b"per-mille" => opts.per_mille = val,
                        b"zero-digit" => opts.zero_digit = val,
                        b"digit" => opts.digit = val,
                        b"pattern-separator" => opts.pattern_separator = val,
                        _ => {}
                    }
                }
                custom = Some(opts);
            }
        }
        let opts: &NumberOptions = custom.as_ref().unwrap_or_else(|| default_number_options());
        let mut out = self.tmp_bytes();
        out.clear();
        let idx = match self.pools.formats.number_index(&pic, opts) {
            Ok(i) => i,
            Err(err) => return Err(self.wrap_format_error(err)),
        };
        let result = match idx {
            Some(i) => self
                .pools
                .formats
                .with_number(i, |np| np.format(self.store, value_arg, &mut out)),
            None => match NumberPicture::parse(&pic, opts) {
                Ok(np) => np.format(self.store, value_arg, &mut out),
                Err(err) => Err(err),
            },
        };
        if let Err(err) = result {
            return Err(self.wrap_format_error(err));
        }
        self.put_bytes(&out).map(Val::Str)
    }

    pub(crate) fn fn_format_integer(&mut self, args: &[Val]) -> Result<Val, Fault> {
        let value_arg = arg_at(args, 0);
        if value_arg == Val::Undef {
            return Ok(Val::Undef);
        }
        let mut pic = self.tmp_bytes();
        pic.clear();
        if let Val::Str(s) = arg_at(args, 1) {
            pic.extend_from_slice(self.store.bytes(s));
        }
        let mut out = self.tmp_bytes();
        out.clear();
        let idx = match self.pools.formats.integer_index(&pic) {
            Ok(i) => i,
            Err(err) => return Err(self.wrap_format_error(err)),
        };
        let result = self
            .pools
            .formats
            .with_integer(idx, |ip| ip.format(self.store, value_arg, &mut out));
        if let Err(err) = result {
            return Err(self.wrap_format_error(err));
        }
        self.put_bytes(&out).map(Val::Str)
    }

    pub(crate) fn fn_parse_integer(&mut self, args: &[Val]) -> Result<Val, Fault> {
        let text_val = arg_at(args, 0);
        if text_val == Val::Undef {
            return Ok(Val::Undef);
        }
        let mut text = self.tmp_bytes();
        text.clear();
        if let Val::Str(s) = text_val {
            text.extend_from_slice(self.store.bytes(s));
        }
        let mut pic = self.tmp_bytes();
        pic.clear();
        if let Val::Str(s) = arg_at(args, 1) {
            pic.extend_from_slice(self.store.bytes(s));
        }
        let idx = match self.pools.formats.integer_index(&pic) {
            Ok(i) => i,
            Err(err) => return Err(self.wrap_format_error(err)),
        };
        let store = &mut *self.store;
        let result = self
            .pools
            .formats
            .with_integer(idx, |ip| ip.parse_text(store, &text));
        match result {
            Ok(v) => Ok(v),
            Err(err) => Err(self.wrap_format_error(err)),
        }
    }

    pub(crate) fn fn_from_millis(&mut self, args: &[Val]) -> Result<Val, Fault> {
        let millis_arg = arg_at(args, 0);
        if millis_arg == Val::Undef {
            return Ok(Val::Undef);
        }
        let mf = to_f64(self.store, millis_arg);
        let millis = if mf.is_nan()
            || mf.is_infinite()
            || mf > 8_640_000_000_000_000.0
            || mf < -8_640_000_000_000_000.0
        {
            9_000_000_000_000_000i64
        } else {
            mf.trunc() as i64
        };
        let mut pic_buf = self.tmp_bytes();
        pic_buf.clear();
        let pic: Option<&[u8]> = match arg_at(args, 1) {
            Val::Str(s) => {
                pic_buf.extend_from_slice(self.store.bytes(s));
                Some(&pic_buf)
            }
            _ => None,
        };
        let tz: Option<&[u8]> = match arg_at(args, 2) {
            Val::Str(s) => Some(self.store.bytes(s)),
            _ => None,
        };
        let mut out = self.tmp_bytes();
        out.clear();
        let idx = match self.pools.formats.date_index(pic) {
            Ok(i) => i,
            Err(err) => return Err(self.wrap_format_error(err)),
        };
        let result = self
            .pools
            .formats
            .with_date(idx, |dp| dp.format(millis, tz, &mut out));
        if let Err(err) = result {
            return Err(self.wrap_format_error(err));
        }
        self.put_bytes(&out).map(Val::Str)
    }

    pub(crate) fn fn_to_millis(&mut self, args: &[Val]) -> Result<Val, Fault> {
        let text_arg = arg_at(args, 0);
        if text_arg == Val::Undef {
            return Ok(Val::Undef);
        }
        let mut text = self.tmp_bytes();
        text.clear();
        if let Val::Str(s) = text_arg {
            text.extend_from_slice(self.store.bytes(s));
        }
        let mut pic_buf = self.tmp_bytes();
        pic_buf.clear();
        let pic: Option<&[u8]> = match arg_at(args, 1) {
            Val::Str(s) => {
                pic_buf.extend_from_slice(self.store.bytes(s));
                Some(&pic_buf)
            }
            _ => None,
        };
        let now = self.state.now_millis;
        let idx = match self.pools.formats.date_index(pic) {
            Ok(i) => i,
            Err(err) => return Err(self.wrap_format_error(err)),
        };
        let result = self
            .pools
            .formats
            .with_date(idx, |dp| dp.parse_text(&text, now));
        match result {
            Ok(Some(millis)) => Ok(Val::Int(millis)),
            Ok(None) => Ok(Val::Undef),
            Err(err) => Err(self.wrap_format_error(err)),
        }
    }

    pub(crate) fn fn_now(&mut self, args: &[Val]) -> Result<Val, Fault> {
        let mut pic_buf = self.tmp_bytes();
        pic_buf.clear();
        let pic: Option<&[u8]> = match arg_at(args, 0) {
            Val::Str(s) => {
                pic_buf.extend_from_slice(self.store.bytes(s));
                Some(&pic_buf)
            }
            _ => None,
        };
        let tz: Option<&[u8]> = match arg_at(args, 1) {
            Val::Str(s) => Some(self.store.bytes(s)),
            _ => None,
        };
        let mut out = self.tmp_bytes();
        out.clear();
        let idx = match self.pools.formats.date_index(pic) {
            Ok(i) => i,
            Err(err) => return Err(self.wrap_format_error(err)),
        };
        let result = self
            .pools
            .formats
            .with_date(idx, |dp| dp.format(self.state.now_millis, tz, &mut out));
        if let Err(err) = result {
            return Err(self.wrap_format_error(err));
        }
        self.put_bytes(&out).map(Val::Str)
    }
}
