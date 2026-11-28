//! Fill a tree with scattered keys and report depth plus the invariant check.
//!
//! `cargo run --release --example probe -- 200000`

use std::env;

use alder_db::{MemoryPager, Tree};

fn main() {
    let count: u64 = env::args()
        .nth(1)
        .and_then(|arg| arg.parse().ok())
        .unwrap_or(200_000);

    let mut tree = Tree::open(MemoryPager::new()).expect("open");
    for i in 0..count {
        let key = ((i.wrapping_mul(2_654_435_761)) % count) as u32;
        tree.put(key, i).expect("put");
    }

    let pairs = tree.scan().expect("scan");
    println!(
        "requested={count} stored={} depth={} check={:?}",
        pairs.len(),
        tree.depth().expect("depth"),
        tree.check()
    );
}
