//! Bottom-up build from a sorted run.
//!
//! Repeated `put` copies the root path per key, which is wasteful when the
//! input is already ordered. This builds leaves left to right and then parent
//! levels, so every page is written once. The commit rule is unchanged (P3):
//! all pages are allocated first and the meta page is written last, so a crash
//! during the load leaves the previous tree or the finished one.
//!
//! Separators are the maximum key of the child below them (P2), read from the
//! rightmost leaf of that subtree.

use crate::btree::Tree;
use crate::page::{Page, INNER_CAP, LEAF_CAP};
use crate::pager::{Error, Pager, PageId, NO_ROOT, ROOT_PAGE};

/// Children per internal node: one key less than the slot count plus the
/// rightmost pointer.
const SPAN: usize = INNER_CAP + 1;

fn assert_sorted(pairs: &[(u32, u64)]) -> Result<(), Error> {
    for (i, pair) in pairs.windows(2).enumerate() {
        if pair[0].0 >= pair[1].0 {
            return Err(Error::Unsorted(i + 1));
        }
    }
    Ok(())
}

fn subtree_max<P: Pager>(pager: &P, id: PageId) -> Result<u32, Error> {
    let node = pager.read(id)?;
    if node.len() == 0 {
        return Ok(0);
    }
    match node.kind() {
        crate::page::Kind::Leaf => Ok(node.leaf_at(node.len() - 1).0),
        _ => subtree_max(pager, node.right()),
    }
}

pub fn bulk_load<P: Pager>(mut pager: P, pairs: &[(u32, u64)]) -> Result<Tree<P>, Error> {
    assert_sorted(pairs)?;
    if pager.page_count() == 0 {
        pager.write(ROOT_PAGE, &Page::meta(NO_ROOT))?;
    }

    let mut level: Vec<PageId> = Vec::new();
    for chunk in pairs.chunks(LEAF_CAP) {
        let mut leaf = Page::leaf();
        for (i, (key, value)) in chunk.iter().enumerate() {
            leaf.set_leaf(i, *key, *value);
        }
        level.push(pager.alloc(&leaf)?);
    }
    if level.is_empty() {
        level.push(pager.alloc(&Page::leaf())?);
    }

    while level.len() > 1 {
        let mut parents = Vec::with_capacity(level.len().div_ceil(SPAN));
        for group in level.chunks(SPAN) {
            let mut node = Page::inner(*group.last().unwrap());
            for (i, child) in group[..group.len() - 1].iter().enumerate() {
                node.set_inner(i, subtree_max(&pager, *child)?, *child);
            }
            parents.push(pager.alloc(&node)?);
        }
        level = parents;
    }

    let root = level[0];
    pager.write(ROOT_PAGE, &Page::meta(root))?;
    Tree::from_parts(pager, root)
}
