//! An implicit treap of code points used for non-monotonic grouping-separator
//! insertions, where a plain `Vec` insert would be quadratic.

#[derive(Clone, Copy)]
struct Node {
    left: i32,
    right: i32,
    size: i32,
    ch: u32,
    prio: u32,
}

/// A rune sequence supporting insertion at a position in logarithmic expected
/// time.
pub(crate) struct Rope {
    nodes: Vec<Node>,
    root: i32,
    seed: u32,
}

impl Rope {
    /// Builds a rope over `src` in linear time.
    pub(crate) fn new(src: &[u32]) -> Self {
        let mut rope = Rope {
            nodes: Vec::with_capacity(src.len()),
            root: -1,
            seed: 0x9E37_79B9,
        };
        rope.build_from(src);
        rope
    }

    fn random_prio(&mut self) -> u32 {
        let mut x = self.seed;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.seed = x;
        x
    }

    fn new_node(&mut self, ch: u32) -> i32 {
        let prio = self.random_prio();
        let idx = self.nodes.len() as i32;
        self.nodes.push(Node {
            left: -1,
            right: -1,
            size: 1,
            ch,
            prio,
        });
        idx
    }

    fn size_of(&self, i: i32) -> i32 {
        if i < 0 {
            return 0;
        }
        self.nodes.get(i as usize).map_or(0, |n| n.size)
    }

    fn update(&mut self, i: i32) {
        if i < 0 {
            return;
        }
        let left = self.nodes.get(i as usize).map_or(-1, |n| n.left);
        let right = self.nodes.get(i as usize).map_or(-1, |n| n.right);
        let size = 1i32
            .saturating_add(self.size_of(left))
            .saturating_add(self.size_of(right));
        if let Some(n) = self.nodes.get_mut(i as usize) {
            n.size = size;
        }
    }

    fn merge(&mut self, a: i32, b: i32) -> i32 {
        if a < 0 {
            return b;
        }
        if b < 0 {
            return a;
        }
        let pa = self.nodes.get(a as usize).map_or(0, |n| n.prio);
        let pb = self.nodes.get(b as usize).map_or(0, |n| n.prio);
        if pa > pb {
            let ar = self.nodes.get(a as usize).map_or(-1, |n| n.right);
            let merged = self.merge(ar, b);
            if let Some(n) = self.nodes.get_mut(a as usize) {
                n.right = merged;
            }
            self.update(a);
            a
        } else {
            let bl = self.nodes.get(b as usize).map_or(-1, |n| n.left);
            let merged = self.merge(a, bl);
            if let Some(n) = self.nodes.get_mut(b as usize) {
                n.left = merged;
            }
            self.update(b);
            b
        }
    }

    fn split(&mut self, root: i32, k: i32) -> (i32, i32) {
        if root < 0 {
            return (-1, -1);
        }
        let left = self.nodes.get(root as usize).map_or(-1, |n| n.left);
        let lsz = self.size_of(left);
        if k <= lsz {
            let (a, b) = self.split(left, k);
            if let Some(n) = self.nodes.get_mut(root as usize) {
                n.left = b;
            }
            self.update(root);
            (a, root)
        } else {
            let right = self.nodes.get(root as usize).map_or(-1, |n| n.right);
            let (a, b) = self.split(right, k - lsz - 1);
            if let Some(n) = self.nodes.get_mut(root as usize) {
                n.right = a;
            }
            self.update(root);
            (root, b)
        }
    }

    fn build_from(&mut self, src: &[u32]) {
        if src.is_empty() {
            self.root = -1;
            return;
        }
        let mut stack: Vec<i32> = Vec::new();
        let mut root = -1i32;
        for &ch in src {
            let idx = self.new_node(ch);
            let mut last = -1i32;
            while let Some(&top) = stack.last() {
                let tp = self.nodes.get(top as usize).map_or(0, |n| n.prio);
                let ip = self.nodes.get(idx as usize).map_or(0, |n| n.prio);
                if tp > ip {
                    break;
                }
                last = top;
                stack.pop();
            }
            if let Some(&top) = stack.last()
                && let Some(n) = self.nodes.get_mut(top as usize)
            {
                n.right = idx;
            }
            if let Some(n) = self.nodes.get_mut(idx as usize) {
                n.left = last;
            }
            stack.push(idx);
            if stack.len() == 1 {
                root = idx;
            }
        }
        self.root = root;
        let mut order = Vec::with_capacity(self.nodes.len());
        let mut work = vec![self.root];
        while let Some(n) = work.pop() {
            if n < 0 {
                continue;
            }
            order.push(n);
            let (l, r) = self
                .nodes
                .get(n as usize)
                .map_or((-1, -1), |node| (node.left, node.right));
            if l >= 0 {
                work.push(l);
            }
            if r >= 0 {
                work.push(r);
            }
        }
        for &n in order.iter().rev() {
            self.update(n);
        }
    }

    /// Returns the number of runes.
    pub(crate) fn len(&self) -> usize {
        self.size_of(self.root).max(0) as usize
    }

    /// Inserts `ins` before position `pos`, clamping `pos` to `[0, len]`.
    pub(crate) fn insert_slice(&mut self, pos: i64, ins: &[u32]) {
        if ins.is_empty() {
            return;
        }
        let len = self.len() as i64;
        let pos = pos.clamp(0, len) as i32;
        let (a, b) = self.split(self.root, pos);
        let mut middle = -1i32;
        for &ch in ins {
            let n = self.new_node(ch);
            middle = self.merge(middle, n);
        }
        let m = self.merge(a, middle);
        self.root = self.merge(m, b);
    }

    /// Drops the first `start` runes and prepends `ins`.
    pub(crate) fn prepend_with_drop(&mut self, start: i64, ins: &[u32]) {
        let len = self.len() as i64;
        let start = start.clamp(0, len) as i32;
        let (_a, b) = self.split(self.root, start);
        let mut middle = -1i32;
        for &ch in ins {
            let n = self.new_node(ch);
            middle = self.merge(middle, n);
        }
        self.root = self.merge(middle, b);
    }

    /// Flattens the rope in order.
    pub(crate) fn flatten(&self) -> Vec<u32> {
        let mut out = Vec::with_capacity(self.len());
        let mut stack: Vec<i32> = Vec::new();
        let mut cur = self.root;
        while cur >= 0 || !stack.is_empty() {
            while cur >= 0 {
                stack.push(cur);
                cur = self.nodes.get(cur as usize).map_or(-1, |n| n.left);
            }
            let Some(top) = stack.pop() else {
                break;
            };
            if let Some(n) = self.nodes.get(top as usize) {
                out.push(n.ch);
                cur = n.right;
            } else {
                cur = -1;
            }
        }
        out
    }
}
