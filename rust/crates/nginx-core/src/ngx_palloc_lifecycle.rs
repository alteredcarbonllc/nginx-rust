//! Reset and destroy tests against unchanged `ngx_palloc.c` on Linux x86_64.
//! No registered C cleanup handler is exercised: that remains a distinct port.

#[cfg(test)]
mod tests {
    use crate::ngx_palloc_large::{NgxFreeResult, NgxPool, NgxPoolAllocation};

    #[test]
    fn matches_original_c_reset_destroy_and_mixed_allocation_traces() {
        let lines = include_str!("../tests/fixtures/palloc_lifecycle.tsv");
        assert_eq!(lines.lines().count(), 8192);
        for (case, row) in lines.lines().enumerate() {
            let fields: Vec<_> = row.split('\t').collect();
            assert_eq!(fields.len(), 10, "columns {case}");
            let size: usize = fields[0].parse().unwrap();
            let mut pool = NgxPool::new(size).unwrap();
            let mut refs: Vec<Option<NgxPoolAllocation>> = Vec::new();
            let mut results = Vec::new();
            let mut resets = 0usize;
            let mut prior_frees = 0usize;
            for token in fields[1].split(',') {
                let p: Vec<_> = token.split(':').collect();
                let mode = p[0];
                if mode == "R" {
                    prior_frees += pool.large_states().filter(|&v| v).count();
                    pool.reset();
                    resets += 1;
                    refs.push(None);
                    results.push("RESET".to_owned());
                    continue;
                }
                let n: usize = p.last().unwrap().parse().unwrap();
                if mode == "F" {
                    let id = refs[n].unwrap();
                    let status = pool.pfree(id);
                    if status == NgxFreeResult::Freed {
                        prior_frees += 1;
                    }
                    results.push(if status == NgxFreeResult::Freed {
                        "OK".to_owned()
                    } else {
                        "DECLINED".to_owned()
                    });
                    refs.push(None);
                    continue;
                }
                let aligned = mode == "M";
                let alignment = if aligned { p[1].parse().unwrap() } else { 0 };
                let result = match mode {
                    "A" => pool.palloc(n).ok(),
                    "N" => pool.pnalloc(n).ok(),
                    "C" => pool.pcalloc(n).ok(),
                    "M" => pool.pmemalign(n, alignment).ok(),
                    _ => panic!("invalid operation {token} / {case}"),
                };
                refs.push(result);
                if let Some(id) = result {
                    let b = pool.bytes_mut(id).unwrap();
                    assert_eq!(b.len(), n, "allocation length {case}");
                    if aligned {
                        assert_eq!(b.as_ptr() as usize % alignment, 0, "alignment {case}");
                    }
                    if mode == "C" {
                        assert!(b.iter().all(|&v| v == 0), "calloc {case}");
                    }
                    b.fill(0x39);
                    results.push(match id {
                        NgxPoolAllocation::Small(v) => format!("S{}:{}", v.block(), v.offset()),
                        NgxPoolAllocation::Large { slot, .. } => {
                            if aligned {
                                format!("L{slot}@0")
                            } else {
                                format!("L{slot}")
                            }
                        }
                    });
                } else {
                    assert!(aligned, "unexpected OOM {case}");
                    results.push("ERR".to_owned());
                }
            }
            assert_eq!(pool.max_small(), fields[2].parse().unwrap(), "max {case}");
            assert_eq!(
                pool.block_count(),
                fields[3].parse().unwrap(),
                "blocks {case}"
            );
            assert_eq!(
                pool.current_block(),
                fields[4].parse().unwrap(),
                "current {case}"
            );
            assert_eq!(results.join(","), fields[5], "operations {case}");
            let states = pool
                .block_states()
                .map(|(a, b)| format!("{a}:{b}"))
                .collect::<Vec<_>>()
                .join(",");
            assert_eq!(states, fields[6], "states {case}");
            let active = pool
                .large_states()
                .map(|v| if v { '1' } else { '0' })
                .collect::<String>();
            assert_eq!(
                if active.is_empty() { "-" } else { &active },
                fields[7],
                "live records {case}"
            );
            assert_eq!(resets, fields[8].parse().unwrap(), "resets {case}");
            let freed = pool.destroy();
            prior_frees += freed.freed_blocks + freed.freed_large;
            assert_eq!(
                prior_frees,
                fields[9].parse().unwrap(),
                "destroy/free count {case}"
            );
        }
    }

    #[test]
    fn reset_revokes_stale_small_and_large_handles_and_preserves_block_count() {
        let mut pool = NgxPool::new(128).unwrap();
        let first_small = pool.palloc(30).unwrap();
        let first_large = pool.pmemalign(16, 64).unwrap();
        let before = pool.block_count();
        pool.reset();
        assert_eq!(pool.block_count(), before);
        assert_eq!(pool.current_block(), 0);
        assert!(
            pool.block_states()
                .all(|(last, failed)| last == 80 && failed == 0)
        );
        assert_eq!(pool.bytes(first_small), None);
        assert_eq!(pool.bytes(first_large), None);
        assert_eq!(pool.pfree(first_large), NgxFreeResult::Declined);
        let second_small = pool.palloc(30).unwrap();
        let second_large = pool.pmemalign(16, 64).unwrap();
        assert_eq!(pool.bytes(first_small), None);
        assert_eq!(pool.bytes(first_large), None);
        assert_eq!(pool.pfree(first_large), NgxFreeResult::Declined);
        assert!(pool.bytes(second_small).is_some());
        assert!(pool.bytes(second_large).is_some());
    }
}
