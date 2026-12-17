//! Reusable match workspace.

/// Sentinel for a frame with no memoisation bit.
pub(crate) const NO_MEMO_BIT: u32 = u32::MAX;

/// High bit of `Frame::alt_pc` recording that the alternative was tried.
pub(crate) const ALT_TRIED: u32 = 1 << 31;

/// A pending alternative saved at a split instruction.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Frame {
    pub(crate) pos: usize,
    pub(crate) trail_len: usize,
    pub(crate) alt_pc: u32,
    pub(crate) memo_bit: u32,
}

/// A lookaround continuation.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Call {
    pub(crate) pc: u32,
    pub(crate) pos: usize,
    pub(crate) frame_base: usize,
    pub(crate) trail_base: usize,
    pub(crate) backward: bool,
    pub(crate) neg: bool,
}

/// Reusable scratch buffers for [`crate::Regex::find_at`].
///
/// A scratch is bound to one thread at a time, but it can be reused across
/// regexes and across calls. Once its buffers have grown to the sizes needed,
/// calls do not allocate.
#[derive(Debug, Default)]
pub struct Scratch {
    pub(crate) regs: Vec<usize>,
    pub(crate) trail_slot: Vec<u32>,
    pub(crate) trail_old: Vec<usize>,
    pub(crate) frames: Vec<Frame>,
    pub(crate) calls: Vec<Call>,
    pub(crate) memo: Vec<u8>,
    pub(crate) memo_touched: Vec<usize>,
    pub(crate) memo_active: bool,
    pub(crate) memo_stride: usize,
    pub(crate) matched: bool,
    pub(crate) match_start: usize,
    pub(crate) match_end: usize,
    pub(crate) ngroups: usize,
}

impl Scratch {
    /// Creates an empty scratch workspace.
    pub fn new() -> Self {
        Self::default()
    }

    fn capacity_bytes(&self) -> usize {
        let mut total = 0usize;
        total = total.saturating_add(self.regs.capacity().saturating_mul(size_of::<usize>()));
        total = total.saturating_add(self.trail_slot.capacity().saturating_mul(size_of::<u32>()));
        total = total.saturating_add(self.trail_old.capacity().saturating_mul(size_of::<usize>()));
        total = total.saturating_add(self.frames.capacity().saturating_mul(size_of::<Frame>()));
        total = total.saturating_add(self.calls.capacity().saturating_mul(size_of::<Call>()));
        total = total.saturating_add(self.memo.capacity());
        total = total.saturating_add(
            self.memo_touched
                .capacity()
                .saturating_mul(size_of::<usize>()),
        );
        total
    }

    /// Releases scratch buffers if their total capacity exceeds `max_bytes`.
    ///
    /// When the scratch holds more than `max_bytes` of buffer capacity, every
    /// buffer is freed and the visible match result is cleared. Otherwise this
    /// method does nothing and performs no allocation.
    pub fn shrink(&mut self, max_bytes: usize) {
        if self.capacity_bytes() <= max_bytes {
            return;
        }
        self.regs = Vec::new();
        self.trail_slot = Vec::new();
        self.trail_old = Vec::new();
        self.frames = Vec::new();
        self.calls = Vec::new();
        self.memo = Vec::new();
        self.memo_touched = Vec::new();
        self.memo_active = false;
        self.memo_stride = 0;
        self.matched = false;
        self.match_start = 0;
        self.match_end = 0;
    }

    /// Returns the byte offset at which a global search continues after the
    /// current match.
    ///
    /// For a non-empty match this is its end offset. For an empty match it is
    /// the next character boundary after the match (not one byte), so matches
    /// are never produced inside a multi-byte character. Returns `None` when
    /// there is no current match or when advancing would go past the end of
    /// `text` (an empty match at the end of the text ends the global search).
    pub fn next_search_start(&self, text: &[u8]) -> Option<usize> {
        if !self.matched {
            return None;
        }
        if self.match_end < self.match_start || self.match_end > text.len() {
            return None;
        }
        if self.match_end > self.match_start {
            return Some(self.match_end);
        }
        let pos = self.match_end;
        if pos >= text.len() {
            return None;
        }
        let (_, sz) = crate::utf8::decode(text, pos);
        let sz = if sz == 0 { 1 } else { sz };
        pos.checked_add(sz).filter(|&next| next <= text.len())
    }

    /// The whole-match span of the last successful match.
    pub fn match_span(&self) -> Option<(usize, usize)> {
        if self.matched {
            Some((self.match_start, self.match_end))
        } else {
            None
        }
    }

    /// Number of capturing groups in the last match's regex.
    pub fn group_count(&self) -> usize {
        self.ngroups
    }

    /// Returns the byte span of group `index`, or `None` if the group did not
    /// participate (or `index` is out of range).
    ///
    /// Group `0` is the whole match. Numbered groups start at `1`.
    pub fn group(&self, index: usize) -> Option<(usize, usize)> {
        if !self.matched {
            return None;
        }
        if index == 0 {
            return Some((self.match_start, self.match_end));
        }
        if index > self.ngroups {
            return None;
        }
        let slot = (index - 1).checked_mul(2)?;
        let s = *self.regs.get(slot)?;
        let e = *self.regs.get(slot + 1)?;
        if s == usize::MAX || e == usize::MAX || s > e {
            None
        } else {
            Some((s, e))
        }
    }

    /// Returns the byte span of a named group from the last successful
    /// match, or `None` if the name is unknown or the group did not
    /// participate.
    pub fn named_group(&self, re: &crate::Regex, name: &[u8]) -> Option<(usize, usize)> {
        let index = re.group_index(name)?;
        self.group(index)
    }

    /// Clears the visible match result without discarding buffer capacity.
    pub fn clear_match(&mut self) {
        self.matched = false;
        self.match_start = 0;
        self.match_end = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::Scratch;

    #[test]
    fn shrink_releases_buffers_only_above_limit() {
        let mut sc = Scratch::new();
        sc.regs.reserve(1024);
        sc.frames.reserve(512);
        sc.memo.reserve(2048);
        let full = sc.capacity_bytes();
        assert!(full > 0);
        sc.shrink(usize::MAX);
        assert_eq!(sc.capacity_bytes(), full);
        sc.shrink(1);
        assert!(sc.capacity_bytes() <= 1);
        assert_eq!(sc.capacity_bytes(), 0);
    }

    #[test]
    fn shrink_after_match_frees_and_stays_reusable() {
        let re = match crate::Regex::new(b"a*b", b"") {
            Ok(r) => r,
            Err(_) => return,
        };
        let text = vec![b'a'; 4096];
        let mut sc = Scratch::new();
        let mut budget = crate::Budget::default();
        let _ = re.find_at(&text, 0, &mut sc, &mut budget);
        assert!(sc.capacity_bytes() > 1024);
        sc.shrink(1024);
        assert!(sc.capacity_bytes() <= 1024);
        let mut budget2 = crate::Budget::default();
        let _ = re.find_at(&text, 0, &mut sc, &mut budget2);
        assert!(sc.capacity_bytes() > 0);
    }
}
