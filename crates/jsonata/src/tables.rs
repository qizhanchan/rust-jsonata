//! Built-in function table.

use std::sync::OnceLock;

use jsonata_parser::{Signature, parse_signature};

/// Identifier of one built-in function.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BuiltinId {
    #[doc = "`$sum`"]
    Sum,
    #[doc = "`$count`"]
    Count,
    #[doc = "`$max`"]
    Max,
    #[doc = "`$min`"]
    Min,
    #[doc = "`$average`"]
    Average,
    #[doc = "`$string`"]
    String,
    #[doc = "`$substring`"]
    Substring,
    #[doc = "`$substringBefore`"]
    SubstringBefore,
    #[doc = "`$substringAfter`"]
    SubstringAfter,
    #[doc = "`$lowercase`"]
    Lowercase,
    #[doc = "`$uppercase`"]
    Uppercase,
    #[doc = "`$length`"]
    Length,
    #[doc = "`$trim`"]
    Trim,
    #[doc = "`$pad`"]
    Pad,
    #[doc = "`$match`"]
    Match,
    #[doc = "`$contains`"]
    Contains,
    #[doc = "`$replace`"]
    Replace,
    #[doc = "`$split`"]
    Split,
    #[doc = "`$join`"]
    Join,
    #[doc = "`$formatNumber`"]
    FormatNumber,
    #[doc = "`$formatBase`"]
    FormatBase,
    #[doc = "`$formatInteger`"]
    FormatInteger,
    #[doc = "`$parseInteger`"]
    ParseInteger,
    #[doc = "`$number`"]
    Number,
    #[doc = "`$floor`"]
    Floor,
    #[doc = "`$ceil`"]
    Ceil,
    #[doc = "`$round`"]
    Round,
    #[doc = "`$abs`"]
    Abs,
    #[doc = "`$sqrt`"]
    Sqrt,
    #[doc = "`$power`"]
    Power,
    #[doc = "`$random`"]
    Random,
    #[doc = "`$boolean`"]
    Boolean,
    #[doc = "`$not`"]
    Not,
    #[doc = "`$map`"]
    Map,
    #[doc = "`$zip`"]
    Zip,
    #[doc = "`$filter`"]
    Filter,
    #[doc = "`$single`"]
    Single,
    #[doc = "`$reduce`"]
    Reduce,
    #[doc = "`$sift`"]
    Sift,
    #[doc = "`$keys`"]
    Keys,
    #[doc = "`$lookup`"]
    Lookup,
    #[doc = "`$append`"]
    Append,
    #[doc = "`$exists`"]
    Exists,
    #[doc = "`$spread`"]
    Spread,
    #[doc = "`$merge`"]
    Merge,
    #[doc = "`$reverse`"]
    Reverse,
    #[doc = "`$each`"]
    Each,
    #[doc = "`$error`"]
    Error,
    #[doc = "`$assert`"]
    Assert,
    #[doc = "`$type`"]
    Type,
    #[doc = "`$sort`"]
    Sort,
    #[doc = "`$shuffle`"]
    Shuffle,
    #[doc = "`$distinct`"]
    Distinct,
    #[doc = "`$base64encode`"]
    Base64Encode,
    #[doc = "`$base64decode`"]
    Base64Decode,
    #[doc = "`$encodeUrlComponent`"]
    EncodeUrlComponent,
    #[doc = "`$encodeUrl`"]
    EncodeUrl,
    #[doc = "`$decodeUrlComponent`"]
    DecodeUrlComponent,
    #[doc = "`$decodeUrl`"]
    DecodeUrl,
    #[doc = "`$eval`"]
    Eval,
    #[doc = "`$toMillis`"]
    ToMillis,
    #[doc = "`$fromMillis`"]
    FromMillis,
    #[doc = "`$clone`"]
    Clone,
    #[doc = "`$now`"]
    Now,
    #[doc = "`$millis`"]
    Millis,
    #[doc = "`$moment`"]
    Moment,
    #[doc = "`$unescapeHtml`"]
    UnescapeHtml,
}

impl BuiltinId {
    pub(crate) const fn index(self) -> usize {
        self as usize
    }
}

/// One entry of the static built-in table.
pub(crate) struct BuiltinDef {
    pub(crate) name: &'static str,
    pub(crate) sig: &'static str,
    pub(crate) arity: u8,
    pub(crate) id: BuiltinId,
}

macro_rules! defs {
    ($($name:literal, $sig:literal, $arity:literal, $id:ident;)*) => {
        pub(crate) const BUILTINS: &[BuiltinDef] = &[
            $(BuiltinDef { name: $name, sig: $sig, arity: $arity, id: BuiltinId::$id }),*
        ];
    };
}

defs! {
    "sum", "<a<n>:n>", 1, Sum;
    "count", "<a:n>", 1, Count;
    "max", "<a<n>:n>", 1, Max;
    "min", "<a<n>:n>", 1, Min;
    "average", "<a<n>:n>", 1, Average;
    "string", "<x-b?:s>", 1, String;
    "substring", "<s-nn?:s>", 3, Substring;
    "substringBefore", "<s-s:s>", 2, SubstringBefore;
    "substringAfter", "<s-s:s>", 2, SubstringAfter;
    "lowercase", "<s-:s>", 1, Lowercase;
    "uppercase", "<s-:s>", 1, Uppercase;
    "length", "<s-:n>", 1, Length;
    "trim", "<s-:s>", 1, Trim;
    "pad", "<s-ns?:s>", 3, Pad;
    "match", "<s-f<s:o>n?:a<o>>", 3, Match;
    "contains", "<s-(sf):b>", 2, Contains;
    "replace", "<s-(sf)(sf)n?:s>", 4, Replace;
    "split", "<s-(sf)n?:a<s>>", 3, Split;
    "join", "<a<s>s?:s>", 2, Join;
    "formatNumber", "<n-so?:s>", 3, FormatNumber;
    "formatBase", "<n-n?:s>", 2, FormatBase;
    "formatInteger", "<n-s:s>", 2, FormatInteger;
    "parseInteger", "<s-s:n>", 2, ParseInteger;
    "number", "<(nsb)-:n>", 1, Number;
    "floor", "<n-:n>", 1, Floor;
    "ceil", "<n-:n>", 1, Ceil;
    "round", "<n-n?:n>", 2, Round;
    "abs", "<n-:n>", 1, Abs;
    "sqrt", "<n-:n>", 1, Sqrt;
    "power", "<n-n:n>", 2, Power;
    "random", "<:n>", 0, Random;
    "boolean", "<x-:b>", 1, Boolean;
    "not", "<x-:b>", 1, Not;
    "map", "<af>", 2, Map;
    "zip", "<a+>", 0, Zip;
    "filter", "<af>", 2, Filter;
    "single", "<af?>", 2, Single;
    "reduce", "<afj?:j>", 3, Reduce;
    "sift", "<o-f?:o>", 2, Sift;
    "keys", "<x-:a<s>>", 1, Keys;
    "lookup", "<x-s:x>", 2, Lookup;
    "append", "<xx:a>", 2, Append;
    "exists", "<x:b>", 1, Exists;
    "spread", "<x-:a<o>>", 1, Spread;
    "merge", "<a<o>:o>", 1, Merge;
    "reverse", "<a:a>", 1, Reverse;
    "each", "<o-f:a>", 2, Each;
    "error", "<s?:x>", 1, Error;
    "assert", "<bs?:x>", 2, Assert;
    "type", "<x:s>", 1, Type;
    "sort", "<af?:a>", 2, Sort;
    "shuffle", "<a:a>", 1, Shuffle;
    "distinct", "<x:x>", 1, Distinct;
    "base64encode", "<s-:s>", 1, Base64Encode;
    "base64decode", "<s-:s>", 1, Base64Decode;
    "encodeUrlComponent", "<s-:s>", 1, EncodeUrlComponent;
    "encodeUrl", "<s-:s>", 1, EncodeUrl;
    "decodeUrlComponent", "<s-:s>", 1, DecodeUrlComponent;
    "decodeUrl", "<s-:s>", 1, DecodeUrl;
    "eval", "<sx?:x>", 2, Eval;
    "toMillis", "<s-s?:n>", 2, ToMillis;
    "fromMillis", "<n-s?s?:s>", 3, FromMillis;
    "clone", "<(oa)-:o>", 1, Clone;
    "now", "<s?s?:s>", 2, Now;
    "millis", "<:n>", 0, Millis;
    "moment", "", 3, Moment;
    "unescapeHtml", "<s:s>", 1, UnescapeHtml;
}

/// Parsed built-in signatures, lazily initialized once per process.
pub(crate) fn builtin_signatures() -> &'static Vec<Option<Signature>> {
    static SIGS: OnceLock<Vec<Option<Signature>>> = OnceLock::new();
    SIGS.get_or_init(|| {
        BUILTINS
            .iter()
            .map(|d| {
                if d.sig.is_empty() {
                    None
                } else {
                    parse_signature(d.sig.as_bytes()).ok()
                }
            })
            .collect()
    })
}
