# alder-db

A copy-on-write B+-tree over a page store, written to have a crash story small
enough to test exhaustively.

Storage engines usually claim "crash safe" and then hide the interesting part in
a buffer pool. Here the interesting part is the whole program: the write path
never modifies a live page. Each `put` copies every node from the root to a
leaf, writes the copies to fresh page ids, and swaps the root pointer in the
meta page last. A crash at any instant leaves either the previous tree or the
new one reachable, never a mix, and never a page whose bytes are half old and
half new.

Keys and values are `u32` and `u64`. There is no delete yet; that is deliberate,
because free-space reuse and crash-safe reclamation are their own problem.

## Install

```sh
cargo build --release
cargo test
```

No dependencies outside `std`.

## Usage

```rust
use alder_db::{MemoryPager, Tree};

let mut tree = Tree::open(MemoryPager::new()).unwrap();
tree.put(7, 70).unwrap();
assert_eq!(tree.get(7).unwrap(), Some(70));
assert_eq!(tree.scan().unwrap(), vec![(7, 70)]);
tree.check().unwrap();
```

`MemoryPager` is the only backend, so nothing survives a process exit yet. It
takes an optional write budget; the test suite uses it to cut the write stream
at every offset of a workload, reopen from the surviving bytes, and assert the
invariants below. `examples/probe.rs` fills a tree with scattered keys and
reports depth and invariant status:

```sh
cargo run --release --example probe -- 200000
```

## Layout

```
src/page.rs   4 KiB page encoding, checksum, split helpers
src/pager.rs  Pager trait, in-memory backend with write budget and snapshots
src/btree.rs  search, insertion with path copying, scan, invariant check
src/load/bulk.rs  sorted-run loader: one write per page, meta still last
tests/crash.rs budget sweep: every crash point, then reopen and verify
examples/probe.rs  bulk fill reporting depth and check status
```

## Invariants

* P1 — a written page is immutable; every model change allocates new pages.
* P2 — keys inside a node strictly increase, and the separator at slot `i`
  bounds the child below it as the maximum key of that child's range.
* P3 — the meta page is written only after the new root exists, so the visible
  root always points at a complete tree.
* P4 — every reachable page carries an FNV-1a checksum; reads reject a mismatch.

`Tree::check` verifies ordering, leaf depth balance and readability.

## Durability and crash behavior

Pages carry a checksum and are sealed on write, so torn bytes are detectable
rather than silently parsed. The commit point is the meta write: pages written
before a crash but not linked from the new root are unreachable and simply leak
until a collector exists. Recovery is "read the meta page and verify the root";
the tests assert that the recovered tree satisfies P1–P4 and that every key holds
either its pre-crash value or the value of the interrupted write.

## Concurrency

One writer, many readers. Readers pin the root they started from; because pages
are never rewritten, their view stays valid while a writer commits new roots.
There is no page-level locking and no reader table, so old roots are not
reclaimed while anyone might still hold them — acceptable while the store is
in-memory.

## Limits

* values are fixed 8 bytes; no overflow pages
* no deletion or compaction
* one writer, no group commit
* single-process only
