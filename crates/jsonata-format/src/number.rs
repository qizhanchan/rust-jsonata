//! XPath `fn:format-number` picture parsing and formatting.

use jsonata_value::{Store, Val};

use crate::Error;
use crate::runes::{
    bytes_to_runes, first_rune, index_rune, index_rune_from, index_seq, last_index_rune,
    last_index_seq, sub_clamped,
};

mod format;

/// Locale-dependent symbols used by `$formatNumber`.
///
/// An empty field selects the default symbol, matching the reference's
/// zero-value options.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NumberOptions {
    /// Decimal separator (default `.`).
    pub decimal_separator: String,
    /// Grouping separator (default `,`).
    pub grouping_separator: String,
    /// Exponent separator (default `e`).
    pub exponent_separator: String,
    /// Infinity symbol (default `Infinity`).
    pub infinity: String,
    /// Minus sign (default `-`).
    pub minus_sign: String,
    /// NaN symbol (default `NaN`).
    pub nan: String,
    /// Percent sign (default `%`).
    pub percent: String,
    /// Per-mille sign (default `‰`).
    pub per_mille: String,
    /// Zero digit of the decimal digit family (default `0`).
    pub zero_digit: String,
    /// Optional-digit sign (default `#`).
    pub digit: String,
    /// Sub-picture separator (default `;`).
    pub pattern_separator: String,
}

impl Default for NumberOptions {
    fn default() -> Self {
        NumberOptions {
            decimal_separator: ".".to_string(),
            grouping_separator: ",".to_string(),
            exponent_separator: "e".to_string(),
            infinity: "Infinity".to_string(),
            minus_sign: "-".to_string(),
            nan: "NaN".to_string(),
            percent: "%".to_string(),
            per_mille: "\u{2030}".to_string(),
            zero_digit: "0".to_string(),
            digit: "#".to_string(),
            pattern_separator: ";".to_string(),
        }
    }
}

#[derive(Clone)]
struct NumProps {
    dec_sep: Vec<u32>,
    dec_sep_r: u32,
    group_sep: Vec<u32>,
    group_sep_r: u32,
    exp_sep: Vec<u32>,
    exp_sep_r: u32,
    infinity: Vec<u32>,
    minus: Vec<u32>,
    nan: Vec<u32>,
    percent: Vec<u32>,
    per_mille: Vec<u32>,
    zero_r: u32,
    digit_r: u32,
    pat_sep_r: u32,
}

fn opt_runes(field: &str, default: &str) -> Vec<u32> {
    let s = if field.is_empty() { default } else { field };
    bytes_to_runes(s.as_bytes())
}

impl NumProps {
    fn new(opts: &NumberOptions) -> Self {
        let dec_sep = opt_runes(&opts.decimal_separator, ".");
        let group_sep = opt_runes(&opts.grouping_separator, ",");
        let exp_sep = opt_runes(&opts.exponent_separator, "e");
        let infinity = opt_runes(&opts.infinity, "Infinity");
        let minus = opt_runes(&opts.minus_sign, "-");
        let nan = opt_runes(&opts.nan, "NaN");
        let percent = opt_runes(&opts.percent, "%");
        let per_mille = opt_runes(&opts.per_mille, "\u{2030}");
        let zero = opt_runes(&opts.zero_digit, "0");
        let digit = opt_runes(&opts.digit, "#");
        let pat_sep = opt_runes(&opts.pattern_separator, ";");
        NumProps {
            dec_sep_r: first_rune(&dec_sep),
            dec_sep,
            group_sep_r: first_rune(&group_sep),
            group_sep,
            exp_sep_r: first_rune(&exp_sep),
            exp_sep,
            infinity,
            minus,
            nan,
            percent,
            per_mille,
            zero_r: first_rune(&zero),
            digit_r: first_rune(&digit),
            pat_sep_r: first_rune(&pat_sep),
        }
    }
}

fn is_digit_family(r: u32, zero_r: u32) -> bool {
    r >= zero_r && r <= zero_r.saturating_add(9)
}

fn is_active_num_char(r: u32, pr: &NumProps) -> bool {
    is_digit_family(r, pr.zero_r)
        || r == pr.dec_sep_r
        || r == pr.exp_sep_r
        || r == pr.group_sep_r
        || r == pr.digit_r
        || r == pr.pat_sep_r
}

#[derive(Clone, Default)]
struct NumPart {
    prefix: Vec<u32>,
    suffix: Vec<u32>,
    active_part: Vec<u32>,
    mantissa_part: Vec<u32>,
    exponent_part: Vec<u32>,
    integer_part: Vec<u32>,
    fractional_part: Vec<u32>,
    subpicture: Vec<u32>,
    has_exponent: bool,
}

#[derive(Clone)]
struct NumPic {
    int_groups: Vec<i64>,
    regular_grouping: i64,
    min_int: i64,
    scaling_factor: i64,
    prefix: Vec<u32>,
    frac_groups: Vec<i64>,
    min_frac: i64,
    max_frac: i64,
    min_exp: i64,
    suffix: Vec<u32>,
    picture: Vec<u32>,
}

impl NumPic {
    fn clone_with_minus(&self, minus: &[u32]) -> NumPic {
        let mut prefix = minus.to_vec();
        prefix.extend_from_slice(&self.prefix);
        NumPic {
            prefix,
            ..self.clone()
        }
    }
}

/// A parsed `$formatNumber` picture (and options), reusable across calls.
#[derive(Clone)]
pub struct NumberPicture {
    props: NumProps,
    variables: [NumPic; 2],
}

impl NumberPicture {
    /// Parses and validates `picture` with `options`.
    pub fn parse(picture: &[u8], options: &NumberOptions) -> Result<Self, Error> {
        let props = NumProps::new(options);
        let pic_runes = bytes_to_runes(picture);
        let mut splits: Vec<(usize, usize)> = Vec::new();
        let mut start = 0usize;
        for (i, &r) in pic_runes.iter().enumerate() {
            if r == props.pat_sep_r {
                splits.push((start, i - start));
                start = i + 1;
            }
        }
        splits.push((start, pic_runes.len() - start));
        if splits.len() > 2 {
            return Err(Error::code("D3080"));
        }
        let mut parts = Vec::with_capacity(splits.len());
        for &(off, len) in &splits {
            let sub = pic_runes.get(off..off.saturating_add(len)).unwrap_or(&[]);
            parts.push(split_parts(sub, &props));
        }
        for parts_item in &parts {
            if let Some(code) = validate_parts(parts_item, &props) {
                return Err(Error::code(code));
            }
        }
        let mut variables: Vec<NumPic> = parts.iter().map(|p| analyse_parts(p, &props)).collect();
        if variables.len() == 1
            && let Some(first) = variables.first()
        {
            let neg = first.clone_with_minus(&props.minus);
            variables.push(neg);
        }
        let mut iter = variables.into_iter();
        let positive = iter.next().ok_or_else(|| Error::code("D3085"))?;
        let negative = iter.next().unwrap_or_else(|| positive.clone());
        Ok(NumberPicture {
            props,
            variables: [positive, negative],
        })
    }

    /// Formats `value` into `out`.
    pub fn format(&self, store: &Store, value: Val, out: &mut Vec<u8>) -> Result<(), Error> {
        format::format_number_impl(store, value, &self.props, &self.variables, out)
    }
}

fn split_parts(sub: &[u32], pr: &NumProps) -> NumPart {
    let mut parts = NumPart {
        subpicture: sub.to_vec(),
        ..NumPart::default()
    };
    let mut prefix_end = 0usize;
    let mut found = false;
    for (i, &r) in sub.iter().enumerate() {
        if is_active_num_char(r, pr) && r != pr.exp_sep_r {
            prefix_end = i;
            found = true;
            break;
        }
    }
    if !found {
        prefix_end = 0;
    }
    let mut suffix_start = sub.len();
    let mut found_suffix = false;
    for (i, &r) in sub.iter().enumerate().rev() {
        if is_active_num_char(r, pr) && r != pr.exp_sep_r {
            suffix_start = i + 1;
            found_suffix = true;
            break;
        }
    }
    if !found_suffix {
        suffix_start = sub.len();
    }
    let prefix = sub.get(..prefix_end).unwrap_or(&[]);
    let suffix = sub.get(suffix_start..).unwrap_or(&[]);
    let active_end = sub.len().saturating_sub(suffix.len());
    let active_part = if prefix_end <= active_end {
        sub.get(prefix_end..active_end).unwrap_or(&[])
    } else {
        &[]
    };
    parts.prefix = prefix.to_vec();
    parts.suffix = suffix.to_vec();
    parts.active_part = active_part.to_vec();

    let exp_pos = index_rune_from(sub, pr.exp_sep_r, prefix.len());
    let (mantissa_slice, exponent_slice): (&[u32], &[u32]) = match exp_pos {
        Some(pos) if pos <= sub.len().saturating_sub(suffix.len()) => {
            parts.has_exponent = true;
            let m = sub_clamped(active_part, 0, pos as i64);
            let e = sub_clamped(active_part, pos as i64 + 1, active_part.len() as i64);
            (m, e)
        }
        _ => {
            parts.has_exponent = false;
            (active_part, &[])
        }
    };
    parts.mantissa_part = mantissa_slice.to_vec();
    parts.exponent_part = exponent_slice.to_vec();

    match index_rune(mantissa_slice, pr.dec_sep_r) {
        None => {
            parts.integer_part = mantissa_slice.to_vec();
            parts.fractional_part = suffix.to_vec();
        }
        Some(dec_pos) => {
            parts.integer_part = sub_clamped(mantissa_slice, 0, dec_pos as i64).to_vec();
            parts.fractional_part = sub_clamped(
                mantissa_slice,
                dec_pos as i64 + 1,
                mantissa_slice.len() as i64,
            )
            .to_vec();
        }
    }
    parts
}

fn count_digit_family(s: &[u32], zero_r: u32) -> i64 {
    s.iter().filter(|&&r| is_digit_family(r, zero_r)).count() as i64
}

fn validate_parts(parts: &NumPart, pr: &NumProps) -> Option<&'static str> {
    let mut err: Option<&'static str> = None;
    let sub = &parts.subpicture;
    let dec_pos = index_rune(sub, pr.dec_sep_r);
    if dec_pos != last_index_rune(sub, pr.dec_sep_r) {
        err = Some("D3081");
    }
    if index_seq(sub, &pr.percent) != last_index_seq(sub, &pr.percent) {
        err = Some("D3082");
    }
    if index_seq(sub, &pr.per_mille) != last_index_seq(sub, &pr.per_mille) {
        err = Some("D3083");
    }
    if index_seq(sub, &pr.percent).is_some() && index_seq(sub, &pr.per_mille).is_some() {
        err = Some("D3084");
    }
    if !parts
        .mantissa_part
        .iter()
        .any(|&ch| is_digit_family(ch, pr.zero_r) || ch == pr.digit_r)
    {
        err = Some("D3085");
    }
    if parts
        .active_part
        .iter()
        .any(|&r| !is_active_num_char(r, pr))
    {
        err = Some("D3086");
    }
    if let Some(dp) = dec_pos {
        let before = dp > 0 && sub.get(dp - 1) == Some(&pr.group_sep_r);
        let after = sub.get(dp + 1) == Some(&pr.group_sep_r);
        if before || after {
            err = Some("D3087");
        }
    } else if parts.integer_part.last() == Some(&pr.group_sep_r) {
        err = Some("D3088");
    }
    if sub
        .windows(2)
        .any(|w| w == [pr.group_sep_r, pr.group_sep_r])
    {
        err = Some("D3089");
    }
    if let Some(opt_pos) = index_rune(&parts.integer_part, pr.digit_r) {
        let before = parts.integer_part.get(..opt_pos).unwrap_or(&[]);
        if count_digit_family(before, pr.zero_r) > 0 {
            err = Some("D3090");
        }
    }
    if let Some(opt_pos) = last_index_rune(&parts.fractional_part, pr.digit_r) {
        let after = parts.fractional_part.get(opt_pos..).unwrap_or(&[]);
        if count_digit_family(after, pr.zero_r) > 0 {
            err = Some("D3091");
        }
    }
    let exp_exists = parts.has_exponent;
    if exp_exists
        && !parts.exponent_part.is_empty()
        && (index_seq(sub, &pr.percent).is_some() || index_seq(sub, &pr.per_mille).is_some())
    {
        err = Some("D3092");
    }
    if exp_exists {
        let bad_exp = parts.exponent_part.is_empty()
            || parts
                .exponent_part
                .iter()
                .any(|&r| !is_digit_family(r, pr.zero_r));
        if bad_exp {
            err = Some("D3093");
        }
    }
    err
}

fn gcd_int(mut a: i64, mut b: i64) -> i64 {
    while b != 0 {
        let t = a % b;
        a = b;
        b = t;
    }
    a.abs()
}

fn regular_repeat(indexes: &[i64]) -> i64 {
    let Some(&first) = indexes.first() else {
        return 0;
    };
    let mut factor = first;
    let mut max_pos = first;
    for &v in indexes.iter().skip(1) {
        factor = gcd_int(factor, v);
        if v > max_pos {
            max_pos = v;
        }
    }
    if factor <= 0 || max_pos < 0 {
        return 0;
    }
    let Ok(max_len) = usize::try_from(max_pos) else {
        return 0;
    };
    let mut present = vec![false; max_len + 1];
    for &v in indexes {
        if v >= 0
            && v <= max_pos
            && let Some(slot) = present.get_mut(v as usize)
        {
            *slot = true;
        }
    }
    for i in 1..=indexes.len() as i64 {
        if i > max_pos / factor {
            return 0;
        }
        let Some(pos) = i.checked_mul(factor) else {
            return 0;
        };
        let Some(&seen) = present.get(pos as usize) else {
            return 0;
        };
        if !seen {
            return 0;
        }
    }
    factor
}

fn grouping_positions(parts: &NumPart, part: &[u32], to_left: bool, pr: &NumProps) -> Vec<i64> {
    let mut positions = Vec::new();
    let mut prefix = Vec::with_capacity(part.len() + 1);
    let mut acc = 0i64;
    prefix.push(0);
    for &r in part {
        if is_digit_family(r, pr.zero_r) || r == pr.digit_r {
            acc += 1;
        }
        prefix.push(acc);
    }
    let total = acc;
    let mut gp = index_rune(part, pr.group_sep_r);
    while let Some(g) = gp {
        let idx = g.min(part.len());
        let count = if to_left {
            prefix.get(idx).copied().unwrap_or(0)
        } else {
            total - prefix.get(idx).copied().unwrap_or(0)
        };
        positions.push(count);
        gp = index_rune_from(&parts.integer_part, pr.group_sep_r, g + 1);
    }
    positions
}

fn analyse_parts(parts: &NumPart, pr: &NumProps) -> NumPic {
    let int_groups = grouping_positions(parts, &parts.integer_part, false, pr);
    let regular_grouping = regular_repeat(&int_groups);
    let frac_groups = grouping_positions(parts, &parts.fractional_part, true, pr);
    let min_int = count_digit_family(&parts.integer_part, pr.zero_r);
    let scaling_factor = min_int;
    let min_frac = count_digit_family(&parts.fractional_part, pr.zero_r);
    let max_frac = min_frac
        + parts
            .fractional_part
            .iter()
            .filter(|&&r| r == pr.digit_r)
            .count() as i64;
    let min_int = if min_int == 0 && max_frac == 0 {
        if parts.has_exponent { 0 } else { 1 }
    } else {
        min_int
    };
    let min_frac = if scaling_factor == 0 && max_frac == 0 && parts.has_exponent {
        1
    } else {
        min_frac
    };
    let max_frac = if scaling_factor == 0 && max_frac == 0 && parts.has_exponent {
        max_frac.max(1)
    } else {
        max_frac
    };
    let mut min_int = min_int;
    let mut min_frac = min_frac;
    if parts.has_exponent && min_int == 0 && parts.integer_part.contains(&pr.digit_r) {
        min_int = 1;
    }
    if min_int == 0 && min_frac == 0 {
        min_frac = 1;
    }
    let min_exp = if parts.has_exponent {
        count_digit_family(&parts.exponent_part, pr.zero_r)
    } else {
        0
    };
    NumPic {
        int_groups,
        regular_grouping,
        min_int,
        scaling_factor,
        prefix: parts.prefix.clone(),
        frac_groups,
        min_frac,
        max_frac,
        min_exp,
        suffix: parts.suffix.clone(),
        picture: parts.subpicture.clone(),
    }
}
