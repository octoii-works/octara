use super::*;

#[test]
fn sum_tree_keeps_dimensions_after_resizes_and_topology_edits() {
    let mut tree = SumTree::default();
    for (key, (height, width)) in [(10.0, 60.0), (30.0, 20.0), (20.0, 40.0)].into_iter().enumerate() {
        tree.insert(key, key, RowSize { height, width });
    }
    assert_eq!(tree.summary(), RowSummary { count: 3, total_height: 60.0, max_width: 60.0 });
    assert_eq!(tree.rank_at(9.0), 0);
    assert_eq!(tree.rank_at(10.0), 1);
    assert_eq!(tree.rank_at(40.0), 2);
    assert_eq!(tree.rank_at(60.0), 3);

    tree.set_size(&0, RowSize { height: 5.0, width: 10.0 });
    assert_eq!(tree.summary(), RowSummary { count: 3, total_height: 55.0, max_width: 40.0 });
    assert_eq!(tree.offset(2), 35.0);
    assert_eq!(tree.rank_at(35.0), 2);
    tree.set_size(&1, RowSize { height: 30.0, width: 95.0 });
    assert_eq!(tree.summary().max_width, 95.0);

    let last = tree.size_of(&2).unwrap();
    tree.remove(&2);
    tree.insert(0, 2, last);
    tree.remove(&1);
    assert_eq!(tree.summary(), RowSummary { count: 2, total_height: 25.0, max_width: 40.0 });
    assert_eq!(tree.rank(&0), Some(1));
    assert_eq!(tree.key_at(0), Some(&2));
    assert_eq!(tree.offset(1), 20.0);
    assert_eq!(tree.rank_at(20.0), 1);
    tree.remove(&0);
    tree.remove(&2);
    assert_eq!(tree.summary(), RowSummary::default());
    assert_eq!(tree.rank_at(0.0), 0);
}

#[test]
fn linear_rebuild_matches_incremental_sizes_after_slots_are_reused() {
    let mut rebuilt = SumTree::default();
    let mut incremental = SumTree::default();
    for tree in [&mut rebuilt, &mut incremental] {
        for key in 0..240u32 {
            tree.insert((key as usize * 17) % (key as usize + 1), key, RowSize::default());
        }
        for key in (0..240).step_by(3) {
            tree.remove(&key);
        }
        for key in 240..275 {
            tree.insert((key as usize * 7) % tree.summary().count, key, RowSize::default());
        }
    }
    let size = |key: &u32| RowSize { height: f64::from(key % 60) * 0.125 + 1.0, width: (key % 13) as f32 };
    rebuilt.rebuild_extents_linear(size);
    for key in 0..275 {
        incremental.set_size(&key, size(&key));
        assert_eq!(rebuilt.size_of(&key), incremental.size_of(&key));
    }
    let summary = rebuilt.summary();
    assert_eq!(summary, incremental.summary());
    for rank in 0..summary.count {
        let key = rebuilt.key_at(rank).unwrap();
        assert_eq!(rebuilt.rank(key), Some(rank));
        assert_eq!(rebuilt.key_at(rank), incremental.key_at(rank));
        assert_eq!(rebuilt.offset(rank), incremental.offset(rank));
        assert_eq!(rebuilt.rank_at(rebuilt.offset(rank)), rank);
    }
    assert_eq!(rebuilt.offset(summary.count), summary.total_height);
    rebuilt.set_size(&42, size(&42));
    rebuilt.remove(&275);
    let first = *rebuilt.key_at(0).unwrap();
    rebuilt.remove(&first);
    assert_eq!(rebuilt.summary().total_height, summary.total_height - size(&first).height);
}

#[test]
#[ignore = "microbenchmark, run in release mode with --ignored --nocapture"]
fn sum_tree_100k_row_update_and_offset() {
    use std::hint::black_box;
    use std::time::{Duration, Instant};

    const ROWS: usize = 100_000;
    const SAMPLES: usize = 10_000;
    let initial = |rank: usize| RowSize { height: 12.0 + (rank % 80) as f64, width: 20.0 + (rank % 420) as f32 };
    let mut tree = SumTree::default();
    let mut linear = Vec::with_capacity(ROWS);
    for rank in 0..ROWS {
        let size = initial(rank);
        tree.insert(rank, rank, size);
        linear.push(size);
    }
    let operations: Vec<_> = (0..SAMPLES)
        .map(|sample| {
            let rank = sample * 79_919 % ROWS;
            let size = initial(rank + 1);
            (rank, size, sample * 37_777 % (ROWS + 1))
        })
        .collect();
    fn time(operations: &[(usize, RowSize, usize)], mut operation: impl FnMut(usize, RowSize, usize) -> f64) -> Duration {
        let start = Instant::now();
        for &(key, size, rank) in black_box(operations) {
            black_box(operation(key, size, rank));
        }
        start.elapsed() / operations.len() as u32
    }
    let sum_tree = time(&operations, |key, size, rank| {
        tree.set_size(&key, size);
        tree.offset(rank)
    });
    let scan = time(&operations, |key, size, rank| {
        linear[key] = size;
        linear[..rank].iter().map(|row| row.height).sum()
    });
    eprintln!("100k rows, per update and offset: SumTree {sum_tree:?}, linear scan {scan:?}");
    assert_eq!(tree.offset(ROWS), linear.iter().map(|row| row.height).sum::<f64>());
    assert!(sum_tree < Duration::from_micros(5), "run with --release and verify the 5 µs target: {sum_tree:?}");
}

#[test]
fn deep_order_keys_use_fixed_size_gap_ordinals() {
    // A deliberately skewed tree exceeds the midpoint precision.
    let mut seq = Seq::new();
    for key in (0..512).rev() {
        seq.push(key);
        seq.nm(seq.root).prio = 0;
        if seq.n(seq.root).l != NIL {
            // Subsequent insertions have higher priority than the current root.
            assert_eq!(seq.n(seq.root).key, key);
        }
    }
    let keys = seq.to_vec();
    assert!(seq.order_key(&511).1 > 0);
    for pair in keys.windows(2) {
        assert!(seq.order_key(&pair[0]) < seq.order_key(&pair[1]));
    }

    // An incremental update inside a gap retains exact order too.
    seq.move_to(&511, 128);
    assert_eq!(seq.index_of(&511), Some(128));
    for pair in seq.to_vec().windows(2) {
        assert!(seq.order_key(&pair[0]) < seq.order_key(&pair[1]));
    }

    // The same encoding handles a gap on the right.
    let mut seq = Seq::new();
    for key in 0..512u32 {
        seq.insert(0, key);
        seq.nm(seq.root).prio = 0;
    }
    for node in seq.nodes.iter_mut().flatten() {
        node.prio = u64::from(node.key) + 1;
    }
    assert!(seq.order_key(&0).1 > 0);
    let OrderKey(midpoint, ordinal) = seq.order_key(&46);
    seq.remove(&47);
    assert!(seq.order_key(&46) == OrderKey(midpoint, ordinal - 1));
    for pair in seq.to_vec().windows(2) {
        assert!(seq.order_key(&pair[0]) < seq.order_key(&pair[1]));
    }
}

/// Differential test against a `Vec` reference on random operations.
#[test]
fn weights_match_reference() {
    let mut seq = Seq::with_weights();
    let mut reference: Vec<(u32, f64)> = Vec::new();
    let mut x: u64 = 7;
    let mut rnd = |m: usize| {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        (x % m.max(1) as u64) as usize
    };
    for k in 0..3_000u32 {
        let i = rnd(reference.len() + 1);
        let w = 1.0 + rnd(40) as f64;
        seq.insert_weighted(i, k, w);
        reference.insert(i, (k, w));
        if k % 3 == 0 {
            let j = rnd(reference.len());
            let w = 1.0 + rnd(40) as f64;
            seq.set_weight(&reference[j].0, w);
            reference[j].1 = w;
        }
        if k % 50 == 0 {
            let i = rnd(reference.len() + 1);
            let want: f64 = reference[..i].iter().map(|e| e.1).sum();
            assert_eq!(seq.prefix_weight(i), want);
            let y = rnd(want as usize + 1) as f64;
            let mut acc = 0.0;
            let expect = reference.iter().position(|e| {
                acc += e.1;
                acc > y
            });
            assert_eq!(seq.index_at_weight(y), expect.unwrap_or(reference.len()));
        }
    }
    assert_eq!(seq.prefix_weight(seq.len()), reference.iter().map(|e| e.1).sum::<f64>());
}

#[test]
fn matches_vec_reference() {
    let mut seq = Seq::new();
    let mut reference: Vec<u32> = Vec::new();
    let mut x: u64 = 42;
    let mut next = 0u32;
    let mut rnd = |m: usize| {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        (x % m.max(1) as u64) as usize
    };
    for step in 0..20_000 {
        match rnd(5) {
            0 | 1 => {
                let i = rnd(reference.len() + 1);
                seq.insert(i, next);
                reference.insert(i, next);
                next += 1;
            }
            2 if !reference.is_empty() => {
                let k = reference[rnd(reference.len())];
                let i = seq.remove(&k).unwrap();
                assert_eq!(reference.remove(i), k);
            }
            3 if !reference.is_empty() => {
                let old = rnd(reference.len());
                let to = rnd(reference.len());
                let key = reference.remove(old);
                reference.insert(to, key);
                assert_eq!(seq.move_to(&key, to), old != to);
            }
            _ if !reference.is_empty() => {
                let i = rnd(reference.len());
                let j = rnd(reference.len());
                assert_eq!(seq.order_key(&reference[i]) < seq.order_key(&reference[j]), i < j);
                assert_eq!(seq.nth(i), Some(&reference[i]));
                assert_eq!(seq.index_of(&reference[i]), Some(i));
                let pivot = reference[i];
                let pos = reference.iter().position(|k| *k == pivot).unwrap();
                assert_eq!(seq.count_while(|k| reference[..pos].contains(k)), pos);
            }
            _ => {}
        }
        assert_eq!(seq.len(), reference.len());
        if step % 997 == 0 {
            assert_eq!(seq.to_vec(), reference);
            for pair in reference.windows(2) {
                assert!(seq.order_key(&pair[0]) < seq.order_key(&pair[1]));
            }
        }
    }
    assert_eq!(seq.to_vec(), reference);
}
