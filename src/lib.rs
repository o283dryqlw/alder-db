//! `alder-db` is a small copy-on-write B-tree over a page store.
//!
//! Why: torn-page handling is the part of storage work that is easy to claim
//! and hard to prove. The write path never touches a live page. Each mutation
//! copies the path from the root and allocates fresh pages, and the root
//! pointer in the meta page is swapped last. A crash therefore leaves either
//! the previous tree or the new one reachable, and nothing in between.
//!
//! Invariants (also listed in `btree`):
//! * P1 written pages are immutable; every model change allocates new pages.
//! * P2 in-node keys strictly increase and separators bound their subtrees.
//! * P3 the meta page is written after the new root exists.
//! * P4 every reachable page carries a valid checksum.
//!
//! Concurrency: one writer, many readers. A reader keeps the root it started
//! from and is unaffected by later writes because old pages are never
//! rewritten. Garbage collection of orphaned pages is not implemented yet.
//!
//! ```
//! use alder_db::{MemoryPager, Tree};
//!
//! let mut tree = Tree::open(MemoryPager::new()).unwrap();
//! tree.put(7, 70).unwrap();
//! assert_eq!(tree.get(7).unwrap(), Some(70));
//! ```

pub mod btree;
pub mod load;
pub mod page;
pub mod pager;

pub use btree::Tree;
pub use load::bulk_load;
pub use pager::{Error, MemoryPager, PageId, Pager};
