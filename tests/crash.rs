use std::collections::HashMap;

use alder_db::{Error, MemoryPager, Tree};

const KEYS: u32 = 900;

fn fill(tree: &mut Tree<MemoryPager>) {
    for key in 0..KEYS {
        tree.put(key, key as u64 * 3).unwrap();
    }
}

#[test]
fn inserts_are_readable_and_ordered() {
    let mut tree = Tree::open(MemoryPager::new()).unwrap();
    fill(&mut tree);
    tree.check().unwrap();

    for key in 0..KEYS {
        assert_eq!(tree.get(key).unwrap(), Some(key as u64 * 3));
    }
    assert_eq!(tree.get(KEYS + 1).unwrap(), None);

    tree.put(42, 1).unwrap();
    assert_eq!(tree.get(42).unwrap(), Some(1));
    let keys: Vec<u32> = tree.scan().unwrap().into_iter().map(|(k, _)| k).collect();
    assert_eq!(keys.len() as u32, KEYS);
    assert!(keys.windows(2).all(|w| w[0] < w[1]));
}

/// P3: stop the pager after `n` writes, then replay from the bytes that made
/// it to the store. The reopened tree must be structurally sound and every key
/// must hold either its pre-crash value or the value the interrupted write was
/// carrying.
#[test]
fn crash_exposes_old_or_new_root_only() {
    let mut observed_partial = 0;

    for budget in 3..=200 {
        let mut last_good: HashMap<u32, u64> = (0..KEYS).map(|k| (k, 0)).collect();
        let pager = MemoryPager::with_budget(budget);
        let mut tree = match Tree::open(pager) {
            Ok(tree) => tree,
            Err(Error::Crash) => continue,
            Err(err) => panic!("open failed: {err:?}"),
        };

        let mut interrupted: Option<(u32, u64)> = None;
        for step in 0..KEYS {
            let key = (step * 37) % KEYS;
            let value = step as u64 + 1;
            match tree.put(key, value) {
                Ok(()) => {
                    last_good.insert(key, value);
                }
                Err(Error::Crash) => {
                    interrupted = Some((key, value));
                    break;
                }
                Err(err) => panic!("put failed: {err:?}"),
            }
        }

        if interrupted.is_some() {
            observed_partial += 1;
        }

        let reopened = Tree::open(tree.into_pager()).expect("recover after crash");
        reopened.check().expect("tree invariants hold after crash");
        for (key, value) in reopened.scan().expect("scan after crash") {
            let old = last_good[&key];
            let fresh = interrupted == Some((key, value));
            assert!(
                value == old || fresh,
                "key {key} holds {value}, expected old {old} or the interrupted value"
            );
        }
    }

    assert!(observed_partial > 50, "budget sweep barely crashed");
}
