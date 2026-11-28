//! Copy-on-write B-tree over a [`Pager`].
//!
//! Order-`INNER_CAP`/`LEAF_CAP` B+-tree. Invariants checked by the tests:
//!
//! * P1 every model mutation allocates new pages (see `page`);
//! * P2 keys inside a node are strictly increasing, and each separator `k` at
//!   slot `i` bounds the subtree at child `i` to keys `<= k`;
//! * P3 the meta page is written after the new root exists, so a crash leaves
//!   either the old or the new tree reachable, never a mix;
//! * P4 every reachable page carries a valid checksum.

use crate::page::{self, Page, INNER_CAP, LEAF_CAP};
use crate::pager::{Error, Pager, PageId, NO_ROOT, ROOT_PAGE};

pub struct Tree<P: Pager> {
    pager: P,
    root: PageId,
}

impl<P: Pager> Tree<P> {
    /// Open the tree, creating an empty one when the pager holds no root.
    pub fn open(mut pager: P) -> Result<Self, Error> {
        if pager.page_count() == 0 {
            pager.write(ROOT_PAGE, &Page::meta(NO_ROOT))?;
        }
        let meta = pager.read(ROOT_PAGE)?;
        if meta.kind() != crate::page::Kind::Meta {
            return Err(Error::Missing(ROOT_PAGE));
        }
        let root = meta.root();
        if root != NO_ROOT {
            return Ok(Tree { pager, root });
        }
        let leaf = Page::leaf();
        let root = pager.alloc(&leaf)?;
        pager.write(ROOT_PAGE, &Page::meta(root))?;
        Ok(Tree { pager, root })
    }

    pub fn into_pager(self) -> P {
        self.pager
    }

    pub fn root(&self) -> PageId {
        self.root
    }

    pub fn get(&self, key: u32) -> Result<Option<u64>, Error> {
        let mut id = self.root;
        loop {
            let node = self.pager.read(id)?;
            match node.kind() {
                crate::page::Kind::Leaf => {
                    return Ok(match node.search(key) {
                        Ok(i) => Some(node.leaf_at(i).1),
                        Err(_) => None,
                    })
                }
                _ => {
                    let i = node.search_inner(key);
                    id = if i < node.len() {
                        node.inner_at(i).1
                    } else {
                        node.right()
                    };
                }
            }
        }
    }

    pub fn put(&mut self, key: u32, value: u64) -> Result<(), Error> {
        let (root, split) = self.insert(self.root, key, value)?;
        let root = match split {
            Some((separator, right)) => {
                let mut fresh = Page::inner(right);
                fresh.insert_inner_at(0, separator, root);
                self.pager.alloc(&fresh)?
            }
            None => root,
        };
        self.pager.write(ROOT_PAGE, &Page::meta(root))?;
        self.root = root;
        Ok(())
    }

    /// Returns the replacement page and, on overflow, the separator plus the
    /// freshly split right sibling.
    fn insert(
        &mut self,
        id: PageId,
        key: u32,
        value: u64,
    ) -> Result<(PageId, Option<(u32, PageId)>), Error> {
        let node = self.pager.read(id)?;
        match node.kind() {
            crate::page::Kind::Leaf => {
                if node.len() >= LEAF_CAP {
                    let (mut left, separator, mut right) = page::split_leaf(&node);
                    if key <= separator {
                        leaf_put(&mut left, key, value);
                    } else {
                        leaf_put(&mut right, key, value);
                    }
                    let left = self.pager.alloc(&left)?;
                    let right = self.pager.alloc(&right)?;
                    Ok((left, Some((separator, right))))
                } else {
                    let mut fresh = node.clone();
                    leaf_put(&mut fresh, key, value);
                    Ok((self.pager.alloc(&fresh)?, None))
                }
            }
            _ => {
                let slot = node.search_inner(key);
                let child = if slot < node.len() {
                    node.inner_at(slot).1
                } else {
                    node.right()
                };
                let (new_child, split) = self.insert(child, key, value)?;
                let mut fresh = node.clone();
                match split {
                    // The child's old upper bound becomes the bound of its new
                    // right half; the split separator takes the freed slot.
                    Some((separator, right)) => {
                        if slot < node.len() {
                            let bound = node.inner_at(slot).0;
                            fresh.set_inner(slot, separator, new_child);
                            fresh.insert_inner_at(slot + 1, bound, right);
                        } else {
                            fresh.set_right(right);
                            let end = fresh.len();
                            fresh.insert_inner_at(end, separator, new_child);
                        }
                    }
                    None => {
                        if slot < fresh.len() {
                            fresh.set_inner(slot, node.inner_at(slot).0, new_child);
                        } else {
                            fresh.set_right(new_child);
                        }
                        return Ok((self.pager.alloc(&fresh)?, None));
                    }
                }
                if fresh.len() > INNER_CAP {
                    let (left, up, right_half) = page::split_inner(&fresh);
                    let left = self.pager.alloc(&left)?;
                    let right_half = self.pager.alloc(&right_half)?;
                    Ok((left, Some((up, right_half))))
                } else {
                    Ok((self.pager.alloc(&fresh)?, None))
                }
            }
        }
    }

    /// All pairs in key order.
    pub fn scan(&self) -> Result<Vec<(u32, u64)>, Error> {
        let mut out = Vec::new();
        self.walk(self.root, &mut out)?;
        Ok(out)
    }

    fn walk(&self, id: PageId, out: &mut Vec<(u32, u64)>) -> Result<(), Error> {
        let node = self.pager.read(id)?;
        match node.kind() {
            crate::page::Kind::Leaf => {
                for i in 0..node.len() {
                    out.push(node.leaf_at(i));
                }
            }
            _ => {
                for i in 0..node.len() {
                    self.walk(node.inner_at(i).1, out)?;
                }
                self.walk(node.right(), out)?;
            }
        }
        Ok(())
    }

    pub fn depth(&self) -> Result<usize, Error> {
        let mut best = 0;
        self.depth_of(self.root, 1, &mut best)?;
        Ok(best)
    }

    fn depth_of(&self, id: PageId, level: usize, best: &mut usize) -> Result<(), Error> {
        *best = (*best).max(level);
        let node = self.pager.read(id)?;
        if node.kind() == crate::page::Kind::Leaf {
            return Ok(());
        }
        for i in 0..node.len() {
            self.depth_of(node.inner_at(i).1, level + 1, best)?;
        }
        self.depth_of(node.right(), level + 1, best)
    }

    /// Structural check: ordering, depth balance and checksums. Used by tests.
    pub fn check(&self) -> Result<(), &'static str> {
        let mut leaves = Vec::new();
        self.check_node(self.root, 0, &mut leaves)?;
        if leaves.windows(2).any(|w| w[0] != w[1]) {
            return Err("leaf depth differs across the tree");
        }
        let mut last: Option<u32> = None;
        for pair in self.scan().map_err(|_| "scan failed")? {
            if let Some(prev) = last {
                if prev >= pair.0 {
                    return Err("keys out of order");
                }
            }
            last = Some(pair.0);
        }
        Ok(())
    }

    fn check_node(&self, id: PageId, depth: usize, leaves: &mut Vec<usize>) -> Result<(), &'static str> {
        let node = self.pager.read(id).map_err(|_| "unreadable page")?;
        match node.kind() {
            crate::page::Kind::Leaf => {
                leaves.push(depth);
                Ok(())
            }
            _ => {
                for i in 0..node.len() {
                    self.check_node(node.inner_at(i).1, depth + 1, leaves)?;
                }
                self.check_node(node.right(), depth + 1, leaves)
            }
        }
    }
}

fn leaf_put(node: &mut Page, key: u32, value: u64) {
    match node.search(key) {
        Ok(slot) => node.set_leaf(slot, key, value),
        Err(slot) => node.insert_leaf_at(slot, key, value),
    }
}

fn inner_put(node: &mut Page, key: u32, child: PageId) {
    let slot = node.search_inner(key);
    node.insert_inner_at(slot, key, child);
}
