//! Fixed-size 4 KiB page format.
//!
//! Invariant P1: a written page is immutable. Every mutation allocates a
//! fresh page and copies the live entries over, so a crash can never leave a
//! half-updated node reachable from the root.
//!
//! Layout: kind (1 byte), len (2 bytes LE), right child (4 bytes), entries,
//! checksum (4 bytes LE, FNV-1a over the first `BODY` bytes).

use crate::pager::{PageId, NO_ROOT};

pub const PAGE_SIZE: usize = 4096;
/// Bytes covered by the checksum; the trailing 4 hold it.
const BODY: usize = PAGE_SIZE - 4;
const HEADER: usize = 7;
const LEAF_ENTRY: usize = 12; // key:4, value:8
const INNER_ENTRY: usize = 8; // key:4, child:4

pub const LEAF_CAP: usize = (BODY - HEADER) / LEAF_ENTRY;
/// One slot is kept spare for the separator of a child split.
pub const INNER_CAP: usize = (BODY - HEADER) / INNER_ENTRY - 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Meta,
    Leaf,
    Inner,
}

#[derive(Clone)]
pub struct Page {
    bytes: [u8; PAGE_SIZE],
}

fn fnv1a(bytes: &[u8]) -> u32 {
    let mut h: u32 = 0x811c_9dc5;
    for b in bytes {
        h ^= *b as u32;
        h = h.wrapping_mul(0x0100_0193);
    }
    h
}

impl Page {
    fn blank(kind: Kind) -> Self {
        let mut bytes = [0u8; PAGE_SIZE];
        bytes[0] = kind as u8;
        Page { bytes }
    }

    pub fn meta(root: PageId) -> Self {
        let mut p = Page::blank(Kind::Meta);
        p.bytes[8..12].copy_from_slice(&root.to_le_bytes());
        p.seal();
        p
    }

    pub fn leaf() -> Self {
        Page::blank(Kind::Leaf)
    }

    pub fn inner(right: PageId) -> Self {
        let mut p = Page::blank(Kind::Inner);
        p.set_right(right);
        p
    }

    pub fn kind(&self) -> Kind {
        match self.bytes[0] {
            0 => Kind::Meta,
            2 => Kind::Inner,
            _ => Kind::Leaf,
        }
    }

    pub fn root(&self) -> PageId {
        u32::from_le_bytes(self.bytes[8..12].try_into().unwrap())
    }

    pub fn len(&self) -> usize {
        u16::from_le_bytes([self.bytes[1], self.bytes[2]]) as usize
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn set_len(&mut self, n: usize) {
        self.bytes[1..3].copy_from_slice(&(n as u16).to_le_bytes());
    }

    pub fn right(&self) -> PageId {
        u32::from_le_bytes(self.bytes[3..7].try_into().unwrap())
    }

    pub fn set_right(&mut self, id: PageId) {
        self.bytes[3..7].copy_from_slice(&id.to_le_bytes());
    }

    pub fn leaf_at(&self, i: usize) -> (u32, u64) {
        let off = HEADER + i * LEAF_ENTRY;
        let key = u32::from_le_bytes(self.bytes[off..off + 4].try_into().unwrap());
        let val = u64::from_le_bytes(self.bytes[off + 4..off + 12].try_into().unwrap());
        (key, val)
    }

    pub fn inner_at(&self, i: usize) -> (u32, PageId) {
        let off = HEADER + i * INNER_ENTRY;
        let key = u32::from_le_bytes(self.bytes[off..off + 4].try_into().unwrap());
        let child = u32::from_le_bytes(self.bytes[off + 4..off + 8].try_into().unwrap());
        (key, child)
    }

    pub fn set_leaf(&mut self, i: usize, key: u32, val: u64) {
        let off = HEADER + i * LEAF_ENTRY;
        self.bytes[off..off + 4].copy_from_slice(&key.to_le_bytes());
        self.bytes[off + 4..off + 12].copy_from_slice(&val.to_le_bytes());
        if i + 1 > self.len() {
            self.set_len(i + 1);
        }
    }

    pub fn set_inner(&mut self, i: usize, key: u32, child: PageId) {
        let off = HEADER + i * INNER_ENTRY;
        self.bytes[off..off + 4].copy_from_slice(&key.to_le_bytes());
        self.bytes[off + 4..off + 8].copy_from_slice(&child.to_le_bytes());
        if i + 1 > self.len() {
            self.set_len(i + 1);
        }
    }

    pub fn insert_leaf_at(&mut self, pos: usize, key: u32, val: u64) {
        for i in (pos..self.len()).rev() {
            let (k, v) = self.leaf_at(i);
            self.set_leaf(i + 1, k, v);
        }
        self.set_leaf(pos, key, val);
    }

    pub fn insert_inner_at(&mut self, pos: usize, key: u32, child: PageId) {
        for i in (pos..self.len()).rev() {
            let (k, c) = self.inner_at(i);
            self.set_inner(i + 1, k, c);
        }
        self.set_inner(pos, key, child);
    }

    /// Lower bound over leaf keys: `Ok` on a hit, `Err` on the insertion slot.
    pub fn search(&self, key: u32) -> Result<usize, usize> {
        let (mut lo, mut hi) = (0usize, self.len());
        while lo < hi {
            let mid = (lo + hi) / 2;
            let k = self.leaf_at(mid).0;
            if k < key {
                lo = mid + 1;
            } else if k > key {
                hi = mid;
            } else {
                return Ok(mid);
            }
        }
        Err(lo)
    }

    /// First slot whose separator is greater than or equal to `key`; slots
    /// hold the maximum key of the child below them.
    pub fn search_inner(&self, key: u32) -> usize {
        let (mut lo, mut hi) = (0usize, self.len());
        while lo < hi {
            let mid = (lo + hi) / 2;
            if self.inner_at(mid).0 < key {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        lo
    }

    pub fn seal(&mut self) {
        let sum = fnv1a(&self.bytes[..BODY]);
        self.bytes[BODY..].copy_from_slice(&sum.to_le_bytes());
    }

    pub fn checksum_ok(&self) -> bool {
        fnv1a(&self.bytes[..BODY]) == u32::from_le_bytes(self.bytes[BODY..].try_into().unwrap())
    }
}

/// Split a full leaf at the midpoint. Returns `(left, separator, right)`,
/// where `separator` is a copy of the last key on the left: searches send
/// `key <= separator` left and `key > separator` right.
pub fn split_leaf(page: &Page) -> (Page, u32, Page) {
    let mid = page.len() / 2;
    let mut left = Page::leaf();
    let mut right = Page::leaf();
    for i in 0..mid {
        let (k, v) = page.leaf_at(i);
        left.set_leaf(i, k, v);
    }
    for i in mid..page.len() {
        let (k, v) = page.leaf_at(i);
        right.set_leaf(i - mid, k, v);
    }
    let separator = left.leaf_at(mid - 1).0;
    (left, separator, right)
}

/// Split a full internal node around slot `mid`, the separator promoted to the
/// parent. The children of `mid` move: its left neighbour keeps the child that
/// sits below `mid`, the new right node inherits the old right pointer.
pub fn split_inner(page: &Page) -> (Page, u32, Page) {
    let mid = page.len() / 2;
    let (separator, mid_child) = page.inner_at(mid);
    let mut left = Page::inner(mid_child);
    for i in 0..mid {
        let (k, c) = page.inner_at(i);
        left.set_inner(i, k, c);
    }
    let mut right = Page::inner(page.right());
    for i in mid + 1..page.len() {
        let (k, c) = page.inner_at(i);
        right.set_inner(i - mid - 1, k, c);
    }
    (left, separator, right)
}

/// Empty meta page marker used before the first root exists.
pub const EMPTY_ROOT: PageId = NO_ROOT;
