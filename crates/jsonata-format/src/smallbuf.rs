//! Small stack-backed buffers with a heap fallback for unusually large data.

/// A sequence stored inline up to `N` elements, spilling to a `Vec` beyond
/// that. Keeps hot formatting paths allocation-free for typical sizes.
#[derive(Clone, Debug)]
pub(crate) enum SmallVec<T: Copy + Default, const N: usize> {
    Inline { buf: [T; N], len: usize },
    Heap(Vec<T>),
}

pub(crate) const RUNE_INLINE: usize = 1024;
pub(crate) const DEC_INLINE: usize = 352;
pub(crate) const MAG_INLINE: usize = 352;

pub(crate) type RuneBuf = SmallVec<u32, RUNE_INLINE>;
pub(crate) type DecBuf = SmallVec<u8, DEC_INLINE>;
pub(crate) type MagBuf = SmallVec<u8, MAG_INLINE>;
pub(crate) type CutBuf = SmallVec<i64, 64>;

impl<T: Copy + Default, const N: usize> Default for SmallVec<T, N> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T: Copy + Default, const N: usize> SmallVec<T, N> {
    pub(crate) fn new() -> Self {
        SmallVec::Inline {
            buf: [T::default(); N],
            len: 0,
        }
    }

    pub(crate) fn from_slice(s: &[T]) -> Self {
        if s.len() <= N {
            let mut buf = [T::default(); N];
            buf[..s.len()].copy_from_slice(s);
            SmallVec::Inline { buf, len: s.len() }
        } else {
            SmallVec::Heap(s.to_vec())
        }
    }

    pub(crate) fn from_vec(v: Vec<T>) -> Self {
        if v.len() <= N {
            Self::from_slice(&v)
        } else {
            SmallVec::Heap(v)
        }
    }

    pub(crate) fn len(&self) -> usize {
        match self {
            SmallVec::Inline { len, .. } => *len,
            SmallVec::Heap(v) => v.len(),
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub(crate) fn as_slice(&self) -> &[T] {
        match self {
            SmallVec::Inline { buf, len } => buf.get(..*len).unwrap_or(&[]),
            SmallVec::Heap(v) => v.as_slice(),
        }
    }

    pub(crate) fn as_mut_slice(&mut self) -> &mut [T] {
        match self {
            SmallVec::Inline { buf, len } => buf.get_mut(..*len).unwrap_or(&mut []),
            SmallVec::Heap(v) => v.as_mut_slice(),
        }
    }

    pub(crate) fn push(&mut self, value: T) {
        match self {
            SmallVec::Inline { buf, len } => {
                if *len < N {
                    buf[*len] = value;
                    *len += 1;
                    return;
                }
            }
            SmallVec::Heap(v) => {
                v.push(value);
                return;
            }
        }
        let old = std::mem::replace(self, SmallVec::Heap(Vec::new()));
        if let SmallVec::Inline { buf, len } = old {
            let mut v = Vec::with_capacity(N.saturating_mul(2));
            v.extend_from_slice(buf.get(..len).unwrap_or(&[]));
            v.push(value);
            *self = SmallVec::Heap(v);
        }
    }

    pub(crate) fn extend_from_slice(&mut self, slice: &[T]) {
        for &item in slice {
            self.push(item);
        }
    }

    pub(crate) fn pop(&mut self) -> Option<T> {
        match self {
            SmallVec::Inline { buf, len } => {
                if *len == 0 {
                    None
                } else {
                    *len -= 1;
                    buf.get(*len).copied()
                }
            }
            SmallVec::Heap(v) => v.pop(),
        }
    }

    pub(crate) fn truncate(&mut self, new_len: usize) {
        match self {
            SmallVec::Inline { len, .. } => {
                if new_len < *len {
                    *len = new_len;
                }
            }
            SmallVec::Heap(v) => v.truncate(new_len),
        }
    }

    pub(crate) fn clear(&mut self) {
        match self {
            SmallVec::Inline { len, .. } => *len = 0,
            SmallVec::Heap(v) => v.clear(),
        }
    }

    pub(crate) fn get(&self, index: usize) -> Option<&T> {
        self.as_slice().get(index)
    }

    pub(crate) fn get_mut(&mut self, index: usize) -> Option<&mut T> {
        self.as_mut_slice().get_mut(index)
    }

    pub(crate) fn first(&self) -> Option<&T> {
        self.as_slice().first()
    }

    pub(crate) fn last(&self) -> Option<&T> {
        self.as_slice().last()
    }

    pub(crate) fn reverse(&mut self) {
        self.as_mut_slice().reverse();
    }
}

/// A small double-ended queue with inline capacity and a `VecDeque` fallback.
pub(crate) struct SmallDeque<T: Copy + Default, const N: usize> {
    inline: [T; N],
    head: usize,
    len: usize,
    heap: Option<std::collections::VecDeque<T>>,
}

impl<T: Copy + Default, const N: usize> SmallDeque<T, N> {
    pub(crate) fn new() -> Self {
        SmallDeque {
            inline: [T::default(); N],
            head: 0,
            len: 0,
            heap: None,
        }
    }

    pub(crate) fn push_front(&mut self, value: T) {
        if let Some(h) = self.heap.as_mut() {
            h.push_front(value);
            return;
        }
        if self.len < N {
            self.head = if self.head == 0 { N - 1 } else { self.head - 1 };
            self.inline[self.head] = value;
            self.len += 1;
            return;
        }
        let mut h = std::collections::VecDeque::with_capacity(N * 2);
        for i in 0..self.len {
            let idx = (self.head + i) % N;
            h.push_back(self.inline[idx]);
        }
        h.push_front(value);
        self.heap = Some(h);
    }

    pub(crate) fn pop_front(&mut self) -> Option<T> {
        if let Some(h) = self.heap.as_mut() {
            return h.pop_front();
        }
        if self.len == 0 {
            return None;
        }
        let value = self.inline[self.head];
        self.head = (self.head + 1) % N;
        self.len -= 1;
        Some(value)
    }
}

impl<const N: usize> SmallDeque<u32, N> {
    pub(crate) fn extend_into(&self, out: &mut RuneBuf) {
        if let Some(h) = self.heap.as_ref() {
            for &v in h {
                out.push(v);
            }
        } else {
            for i in 0..self.len {
                let idx = (self.head + i) % N;
                out.push(self.inline[idx]);
            }
        }
    }
}
