use alder_db::{bulk_load, Error, MemoryPager, Tree};

fn run(pairs: &[(u32, u64)]) -> Vec<(u32, u64)> {
    (0..pairs.len() as u32).map(|i| (i * 2, i as u64)).collect()
}

#[test]
fn bulk_load_matches_sequential_puts() {
    let pairs = run(&[(0, 0); 2_000]);
    let tree = bulk_load(MemoryPager::new(), &pairs).expect("load");
    tree.check().expect("invariants");
    assert_eq!(tree.scan().expect("scan"), pairs);

    let mut sequential = Tree::open(MemoryPager::new()).expect("open");
    for (key, value) in &pairs {
        sequential.put(*key, *value).expect("put");
    }
    assert_eq!(tree.depth().expect("depth"), sequential.depth().expect("depth"));
}

#[test]
fn empty_input_yields_an_empty_tree() {
    let tree = bulk_load(MemoryPager::new(), &[]).expect("load");
    assert!(tree.scan().expect("scan").is_empty());
    tree.check().expect("invariants");
}

#[test]
fn unsorted_input_is_rejected() {
    let pairs = vec![(1, 1), (3, 3), (3, 4)];
    match bulk_load(MemoryPager::new(), &pairs) {
        Err(Error::Unsorted(2)) => {}
        Err(err) => panic!("wrong error: {err:?}"),
        Ok(_) => panic!("unsorted input accepted"),
    }
}

/// P3 under the loader: cutting the writes at the meta page leaves the old
/// (empty) tree, cutting after it leaves the complete run. Never a fragment.
#[test]
fn crash_during_load_yields_empty_or_full_tree() {
    let pairs = run(&[(0, 0); 4_000]);
    let mut saw_empty = false;
    let mut saw_full = false;

    for budget in 1..=40 {
        let pager = MemoryPager::with_budget(budget);
        let survivor = pager.snapshot().without_budget();
        match bulk_load(pager, &pairs) {
            Ok(tree) => {
                tree.check().expect("invariants");
                assert_eq!(tree.scan().expect("scan"), pairs);
                saw_full = true;
            }
            Err(Error::Crash) => {
                let tree = Tree::open(survivor).expect("reopen");
                let found = tree.scan().expect("scan");
                assert!(found.is_empty() || found == pairs);
                saw_empty |= found.is_empty();
            }
            Err(err) => panic!("unexpected: {err:?}"),
        }
    }

    assert!(saw_empty, "sweep never crashed before the commit");
    assert!(saw_full, "sweep never finished a load");
}
