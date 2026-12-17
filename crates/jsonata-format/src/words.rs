//! English number words shared by integer formatting and parsed date/time
//! components.

use std::sync::OnceLock;

use crate::runes::is_js_space;
use crate::smallbuf::RuneBuf;

const FEW: [&str; 20] = [
    "Zero",
    "One",
    "Two",
    "Three",
    "Four",
    "Five",
    "Six",
    "Seven",
    "Eight",
    "Nine",
    "Ten",
    "Eleven",
    "Twelve",
    "Thirteen",
    "Fourteen",
    "Fifteen",
    "Sixteen",
    "Seventeen",
    "Eighteen",
    "Nineteen",
];
const ORDINALS: [&str; 20] = [
    "Zeroth",
    "First",
    "Second",
    "Third",
    "Fourth",
    "Fifth",
    "Sixth",
    "Seventh",
    "Eighth",
    "Ninth",
    "Tenth",
    "Eleventh",
    "Twelfth",
    "Thirteenth",
    "Fourteenth",
    "Fifteenth",
    "Sixteenth",
    "Seventeenth",
    "Eighteenth",
    "Nineteenth",
];
const DECADES: [&str; 9] = [
    "Twenty", "Thirty", "Forty", "Fifty", "Sixty", "Seventy", "Eighty", "Ninety", "Hundred",
];
const MAGNITUDES: [&str; 4] = ["Thousand", "Million", "Billion", "Trillion"];

/// One group of words for the date matcher, all uppercase.
pub(crate) struct WordList {
    pub(crate) ch: u32,
    pub(crate) words: Vec<Vec<u32>>,
}

/// Words grouped by their first (uppercase) letter, preserving reference
/// order within each group.
pub(crate) struct WordTable {
    pub(crate) lists: Vec<WordList>,
}

impl WordTable {
    /// Finds the list for an initial uppercase code point.
    pub(crate) fn list_for(&self, ch: u32) -> Option<usize> {
        self.lists.iter().position(|l| l.ch == ch)
    }
}

/// Returns the shared word table, built once.
pub(crate) fn word_table() -> &'static WordTable {
    static TABLE: OnceLock<WordTable> = OnceLock::new();
    TABLE.get_or_init(build_word_table)
}

fn add_ordered(seen: &mut Vec<String>, ordered: &mut Vec<String>, word: String) {
    if !seen.contains(&word) {
        seen.push(word.clone());
        ordered.push(word);
    }
}

fn build_word_table() -> WordTable {
    let mut seen = Vec::new();
    let mut ordered: Vec<String> = Vec::new();
    for w in FEW {
        add_ordered(&mut seen, &mut ordered, w.to_ascii_lowercase());
    }
    for w in ORDINALS {
        add_ordered(&mut seen, &mut ordered, w.to_ascii_lowercase());
    }
    for w in DECADES {
        let lw = w.to_ascii_lowercase();
        add_ordered(&mut seen, &mut ordered, lw.clone());
        let stem = lw.get(..lw.len().saturating_sub(1)).unwrap_or("");
        add_ordered(&mut seen, &mut ordered, format!("{stem}ieth"));
    }
    add_ordered(&mut seen, &mut ordered, "hundredth".to_string());
    for w in MAGNITUDES {
        let lw = w.to_ascii_lowercase();
        add_ordered(&mut seen, &mut ordered, lw.clone());
        add_ordered(&mut seen, &mut ordered, format!("{lw}th"));
    }
    add_ordered(&mut seen, &mut ordered, "and".to_string());

    let mut lists: Vec<WordList> = Vec::new();
    for word in ordered {
        let mut upper = Vec::with_capacity(word.len());
        for b in word.bytes() {
            let c = if b.is_ascii_lowercase() { b - 32 } else { b };
            upper.push(u32::from(c));
        }
        let Some(&ch) = upper.first() else {
            continue;
        };
        if let Some(idx) = lists.iter().position(|l| l.ch == ch) {
            if let Some(l) = lists.get_mut(idx) {
                l.words.push(upper);
            }
        } else {
            lists.push(WordList {
                ch,
                words: vec![upper],
            });
        }
    }
    WordTable { lists }
}

/// Looks up a lowercase ASCII word's numeric value.
fn word_value(word: &[u32]) -> Option<f64> {
    if word.is_empty() || word.len() > 16 {
        return None;
    }
    let mut buf = [0u8; 16];
    for (i, &r) in word.iter().enumerate() {
        if r > 127 {
            return None;
        }
        let c = r as u8;
        let c = if c.is_ascii_uppercase() { c + 32 } else { c };
        buf[i] = c;
    }
    let s = buf.get(..word.len())?;
    let val = match s {
        b"zero" | b"zeroth" => 0.0,
        b"one" | b"first" => 1.0,
        b"two" | b"second" => 2.0,
        b"three" | b"third" => 3.0,
        b"four" | b"fourth" => 4.0,
        b"five" | b"fifth" => 5.0,
        b"six" | b"sixth" => 6.0,
        b"seven" | b"seventh" => 7.0,
        b"eight" | b"eighth" => 8.0,
        b"nine" | b"ninth" => 9.0,
        b"ten" | b"tenth" => 10.0,
        b"eleven" | b"eleventh" => 11.0,
        b"twelve" | b"twelfth" => 12.0,
        b"thirteen" | b"thirteenth" => 13.0,
        b"fourteen" | b"fourteenth" => 14.0,
        b"fifteen" | b"fifteenth" => 15.0,
        b"sixteen" | b"sixteenth" => 16.0,
        b"seventeen" | b"seventeenth" => 17.0,
        b"eighteen" | b"eighteenth" => 18.0,
        b"nineteen" | b"nineteenth" => 19.0,
        b"twenty" | b"twentieth" => 20.0,
        b"thirty" | b"thirtieth" => 30.0,
        b"forty" | b"fortieth" => 40.0,
        b"fifty" | b"fiftieth" => 50.0,
        b"sixty" | b"sixtieth" => 60.0,
        b"seventy" | b"seventieth" => 70.0,
        b"eighty" | b"eightieth" => 80.0,
        b"ninety" | b"ninetieth" => 90.0,
        b"hundred" | b"hundreith" | b"hundredth" => 100.0,
        b"thousand" | b"thousandth" => 1_000.0,
        b"million" | b"millionth" => 1_000_000.0,
        b"billion" | b"billionth" => 1_000_000_000.0,
        b"trillion" | b"trillionth" => 1_000_000_000_000.0,
        b"and" => f64::NAN,
        _ => return None,
    };
    Some(val)
}

fn lower_ascii(r: u32) -> u32 {
    if (u32::from(b'A')..=u32::from(b'Z')).contains(&r) {
        r + 32
    } else {
        r
    }
}

fn process_word(part: &[u32], segs: &mut Vec<f64>) -> bool {
    let Some(val) = word_value(part) else {
        return false;
    };
    if val.is_nan() {
        return false;
    }
    if val < 100.0 {
        let top = segs.pop().unwrap_or(0.0);
        if top >= 1000.0 {
            segs.push(top);
            segs.push(val);
        } else {
            segs.push(top + val);
        }
    } else {
        let last = segs.pop().unwrap_or(0.0);
        segs.push(last * val);
    }
    true
}

/// Converts English number words to a number, returning NaN when a word is
/// unknown or the text is malformed.
pub(crate) fn words_to_number(text: &[u32]) -> f64 {
    let mut segs: Vec<f64> = vec![0.0];
    let len = text.len();
    let mut start = 0usize;
    let mut i = 0usize;
    while i < len {
        let r = text.get(i).copied().unwrap_or(0);
        if r == u32::from(b',') && i + 1 < len && text.get(i + 1).is_some_and(|&c| is_js_space(c)) {
            if !process_word(text.get(start..i).unwrap_or(&[]), &mut segs) {
                return f64::NAN;
            }
            i += 2;
            start = i;
            continue;
        }
        if is_js_space(r)
            && i + 4 < len
            && text.get(i + 1).map(|&c| lower_ascii(c)) == Some(u32::from(b'a'))
            && text.get(i + 2).map(|&c| lower_ascii(c)) == Some(u32::from(b'n'))
            && text.get(i + 3).map(|&c| lower_ascii(c)) == Some(u32::from(b'd'))
            && text.get(i + 4).is_some_and(|&c| is_js_space(c))
        {
            if !process_word(text.get(start..i).unwrap_or(&[]), &mut segs) {
                return f64::NAN;
            }
            i += 5;
            start = i;
            continue;
        }
        if is_js_space(r) || r == u32::from(b'\\') || r == u32::from(b'-') {
            if !process_word(text.get(start..i).unwrap_or(&[]), &mut segs) {
                return f64::NAN;
            }
            i += 1;
            start = i;
            continue;
        }
        i += 1;
    }
    if !process_word(text.get(start..).unwrap_or(&[]), &mut segs) {
        return f64::NAN;
    }
    segs.iter().sum()
}

fn push_ascii(out: &mut RuneBuf, text: &str) {
    for b in text.bytes() {
        out.push(u32::from(b));
    }
}

fn lookup_words(num: f64, prev: bool, ord: bool, out: &mut RuneBuf) {
    if !num.is_finite() || num < 0.0 {
        return;
    }
    if num <= 19.0 {
        if prev {
            push_ascii(out, " and ");
        }
        let idx = num.trunc().clamp(0.0, 19.0) as usize;
        let word = if ord { ORDINALS.get(idx) } else { FEW.get(idx) };
        if let Some(w) = word {
            push_ascii(out, w);
        }
    } else if num < 100.0 {
        let tens = (num / 10.0).floor() as i64;
        let rem = (num.trunc() as i64) % 10;
        if prev {
            push_ascii(out, " and ");
        }
        if (2..=10).contains(&tens)
            && let Some(w) = DECADES.get((tens - 2) as usize)
        {
            if ord && rem == 0 {
                let stem = w.get(..w.len().saturating_sub(1)).unwrap_or("");
                push_ascii(out, stem);
                push_ascii(out, "ieth");
            } else {
                push_ascii(out, w);
            }
        }
        if rem > 0 {
            push_ascii(out, "-");
            lookup_words(rem as f64, false, ord, out);
        }
    } else if num < 1000.0 {
        let hundreds = (num / 100.0).floor() as usize;
        let rem = (num.trunc() as i64) % 100;
        if prev {
            push_ascii(out, ", ");
        }
        if let Some(w) = FEW.get(hundreds) {
            push_ascii(out, w);
        }
        push_ascii(out, " Hundred");
        if rem > 0 {
            lookup_words(rem as f64, true, ord, out);
        } else if ord {
            push_ascii(out, "th");
        }
    } else {
        let mut mag = (num.log10() / 3.0).floor();
        if !mag.is_finite() || mag < 1.0 {
            mag = 1.0;
        }
        if mag > MAGNITUDES.len() as f64 {
            mag = MAGNITUDES.len() as f64;
        }
        let mag = mag as usize;
        let factor = match mag {
            1 => 1_000.0,
            2 => 1_000_000.0,
            3 => 1_000_000_000.0,
            _ => 1_000_000_000_000.0,
        };
        let mant = (num / factor).floor();
        let rem = num - mant * factor;
        if prev {
            push_ascii(out, ", ");
        }
        lookup_words(mant, false, false, out);
        push_ascii(out, " ");
        if let Some(w) = MAGNITUDES.get(mag.saturating_sub(1)) {
            push_ascii(out, w);
        }
        if rem > 0.0 {
            lookup_words(rem, true, ord, out);
        } else if ord {
            push_ascii(out, "th");
        }
    }
}

/// Converts a non-negative number to English words as ASCII code points.
pub(crate) fn number_to_words(value: f64, ordinal: bool) -> RuneBuf {
    let mut out = RuneBuf::new();
    if value.is_nan() || !value.is_finite() {
        return out;
    }
    lookup_words(value, false, ordinal, &mut out);
    out
}
