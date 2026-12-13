//! Differential tests for native allocation failures in `ngx_palloc.c`.
//!
//! The fixtures are produced by `rust/reference/palloc_faults.c` and
//! `rust/reference/palloc_cleanup_faults.c`, which run the unmodified C pool
//! with numbered `posix_memalign()`/`malloc()` failures. The Rust pools
//! replay them through [`NgxAllocFaultPlan`](crate::ngx_palloc::NgxAllocFaultPlan).

#[cfg(test)]
mod tests {
    use crate::ngx_palloc::{NgxAllocFaultPlan, NgxSmallPoolError};
    use crate::ngx_palloc_cleanup::NgxCleanupPool;
    use crate::ngx_palloc_large::{NgxFreeResult, NgxPool, NgxPoolAllocation};

    fn plan(field: &str) -> NgxAllocFaultPlan {
        if field == "-" {
            return NgxAllocFaultPlan::none();
        }
        NgxAllocFaultPlan::failing(field.split(';').map(|v| v.parse::<u64>().unwrap()))
    }

    fn render(allocation: NgxPoolAllocation) -> String {
        match allocation {
            NgxPoolAllocation::Small(v) => format!("S{}:{}", v.block(), v.offset()),
            NgxPoolAllocation::Large { slot, .. } => format!("L{slot}"),
        }
    }

    fn states(states: impl Iterator<Item = (usize, usize)>) -> String {
        states
            .map(|(last, failed)| format!("{last}:{failed}"))
            .collect::<Vec<_>>()
            .join(",")
    }

    fn large(states: impl Iterator<Item = bool>) -> String {
        let s: String = states.map(|live| if live { '1' } else { '0' }).collect();
        if s.is_empty() { "-".to_string() } else { s }
    }

    /// Checks a fresh allocation (zeroed for pcalloc) and fills it with 0x39,
    /// like the C verifier.
    fn touch(pool: &mut NgxPool, allocation: NgxPoolAllocation, zeroed: bool, case: usize) {
        let bytes = pool
            .bytes_mut(allocation)
            .expect("fresh allocation is live");
        if zeroed {
            assert!(bytes.iter().all(|&b| b == 0), "pcalloc not zeroed {case}");
        }
        bytes.fill(0x39);
    }

    #[test]
    fn matches_4096_original_c_traces_with_injected_native_allocation_failures() {
        let fixture = include_str!("../tests/fixtures/palloc_faults.tsv");
        let mut rows = 0;
        let mut failed_ops = 0;

        for (case, line) in fixture.lines().enumerate() {
            let c: Vec<&str> = line.split('\t').collect();
            assert_eq!(c.len(), 11, "fields {case}");
            let size: usize = c[0].parse().unwrap();

            let mut pool = match NgxPool::with_fault_plan(size, plan(c[1])) {
                Ok(pool) => pool,
                Err(NgxSmallPoolError::OutOfMemory) => {
                    assert_eq!(c[3], "NULL", "create {case}");
                    assert!(c[4..10].iter().all(|&f| f == "-"), "columns {case}");
                    assert_eq!(c[10], "1", "calls {case}");
                    rows += 1;
                    continue;
                }
                Err(e) => panic!("unexpected create error {e:?} {case}"),
            };
            assert_eq!(c[3], "OK", "create {case}");

            let mut refs: Vec<Option<NgxPoolAllocation>> = Vec::new();
            let mut out = Vec::new();

            for op in c[2].split(',') {
                let parts: Vec<&str> = op.split(':').collect();
                let n = || parts[parts.len() - 1].parse::<usize>().unwrap();
                let mut result = None;

                let token = match parts[0] {
                    "R" => {
                        pool.reset();
                        "RESET".to_string()
                    }
                    "F" => {
                        let target = refs[n()].expect("free target is an allocation");
                        match pool.pfree(target) {
                            NgxFreeResult::Freed => "OK".to_string(),
                            NgxFreeResult::Declined => "DECLINED".to_string(),
                        }
                    }
                    "A" | "N" | "C" => {
                        let r = match parts[0] {
                            "A" => pool.palloc(n()),
                            "N" => pool.pnalloc(n()),
                            _ => pool.pcalloc(n()),
                        };
                        match r {
                            Ok(a) => {
                                touch(&mut pool, a, parts[0] == "C", case);
                                result = Some(a);
                                render(a)
                            }
                            Err(NgxSmallPoolError::OutOfMemory) => "NULL".to_string(),
                            Err(e) => panic!("unexpected error {e:?} {case}"),
                        }
                    }
                    "M" => {
                        let alignment: usize = parts[1].parse().unwrap();
                        match pool.pmemalign(n(), alignment) {
                            Ok(a) => {
                                let address = pool.bytes(a).unwrap().as_ptr() as usize;
                                touch(&mut pool, a, false, case);
                                result = Some(a);
                                format!("{}@{}", render(a), address % alignment)
                            }
                            Err(_) => "NULL".to_string(),
                        }
                    }
                    other => panic!("unknown op {other} {case}"),
                };

                if token == "NULL" {
                    failed_ops += 1;
                }
                refs.push(result);
                out.push(token);
            }

            assert_eq!(out.join(","), c[4], "operations {case}");
            assert_eq!(pool.max_small().to_string(), c[5], "max {case}");
            assert_eq!(pool.block_count().to_string(), c[6], "blocks {case}");
            assert_eq!(pool.current_block().to_string(), c[7], "current {case}");
            assert_eq!(states(pool.block_states()), c[8], "states {case}");
            assert_eq!(large(pool.large_states()), c[9], "large {case}");
            assert_eq!(
                pool.native_allocation_calls().to_string(),
                c[10],
                "calls {case}"
            );
            rows += 1;
        }

        assert_eq!(rows, 4096);
        assert!(failed_ops > 1000, "fixture must exercise failures");
    }

    #[test]
    fn matches_4096_original_c_cleanup_registration_traces_with_failures() {
        let fixture = include_str!("../tests/fixtures/palloc_cleanup_faults.tsv");
        let mut rows = 0;

        for (case, line) in fixture.lines().enumerate() {
            let c: Vec<&str> = line.split('\t').collect();
            assert_eq!(c.len(), 12, "fields {case}");
            let size: usize = c[0].parse().unwrap();

            let mut pool = match NgxCleanupPool::with_fault_plan(size, plan(c[1])) {
                Ok(pool) => pool,
                Err(NgxSmallPoolError::OutOfMemory) => {
                    assert_eq!(c[3], "NULL", "create {case}");
                    assert!(c[4..11].iter().all(|&f| f == "-"), "columns {case}");
                    assert_eq!(c[11], "1", "calls {case}");
                    rows += 1;
                    continue;
                }
                Err(e) => panic!("unexpected create error {e:?} {case}"),
            };
            assert_eq!(c[3], "OK", "create {case}");

            let mut out = Vec::new();

            for op in c[2].split(',') {
                let (kind, n) = op.split_once(':').unwrap();
                let n: usize = n.parse().unwrap();

                let token = match kind {
                    "P" => match pool.palloc(n) {
                        Ok(a) => render(a),
                        Err(NgxSmallPoolError::OutOfMemory) => "NULL".to_string(),
                        Err(e) => panic!("unexpected error {e:?} {case}"),
                    },
                    "U" => match pool.cleanup_add(n) {
                        Ok(id) => {
                            let node = render(pool.node_allocation(id).unwrap());
                            let data = pool
                                .data_allocation(id)
                                .map_or_else(|| "-".to_string(), render);
                            format!("{node}/{data}")
                        }
                        Err(NgxSmallPoolError::OutOfMemory) => "NULL".to_string(),
                        Err(e) => panic!("unexpected error {e:?} {case}"),
                    },
                    other => panic!("unknown op {other} {case}"),
                };
                out.push(token);
            }

            assert_eq!(out.join(","), c[4], "operations {case}");
            assert_eq!(pool.max_small().to_string(), c[5], "max {case}");
            assert_eq!(pool.block_count().to_string(), c[6], "blocks {case}");
            assert_eq!(pool.current_block().to_string(), c[7], "current {case}");
            assert_eq!(states(pool.block_states()), c[8], "states {case}");
            assert_eq!(large(pool.large_states()), c[9], "large {case}");
            assert_eq!(
                pool.handler_states().count().to_string(),
                c[10],
                "cleanups {case}"
            );
            assert_eq!(
                pool.native_allocation_calls().to_string(),
                c[11],
                "calls {case}"
            );
            rows += 1;
        }

        assert_eq!(rows, 4096);
    }

    #[test]
    fn failed_native_allocations_leave_pool_state_unchanged() {
        // Call 0 creates the pool, call 1 is the first large buffer,
        // call 2 the first new small block.
        let mut pool = NgxPool::with_fault_plan(128, NgxAllocFaultPlan::failing([1, 2])).unwrap();
        let before = (pool.block_count(), states(pool.block_states()));

        assert_eq!(pool.palloc(4000), Err(NgxSmallPoolError::OutOfMemory));
        assert_eq!(large(pool.large_states()), "-");

        pool.palloc(40).unwrap();
        assert_eq!(pool.palloc(40), Err(NgxSmallPoolError::OutOfMemory));
        assert_eq!(pool.block_count(), before.0);
        assert_eq!(states(pool.block_states()), "120:0");
        assert_eq!(pool.native_allocation_calls(), 3);

        // Call 3 succeeds.
        assert!(pool.palloc(40).is_ok());
        assert_eq!(pool.block_count(), 2);
    }

    #[test]
    fn invalid_alignment_still_counts_one_native_call() {
        let mut pool = NgxPool::new(1024).unwrap();
        assert!(pool.pmemalign(64, 24).is_err());
        assert_eq!(pool.native_allocation_calls(), 2);
    }
}
