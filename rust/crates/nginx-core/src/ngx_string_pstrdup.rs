//! Byte-preserving port of `ngx_pstrdup()` from `src/core/ngx_string.c`.
//! The original requests `src->len` bytes from `ngx_pnalloc()`, returns NULL
//! if allocation fails, and copies exactly that many bytes without appending
//! a NUL.
//!
//! [`ngx_pstrdup_in`] runs it on the real [`NgxPool`] and returns the
//! allocation handle (the C pointer); it is differentially tested against
//! the unmodified C pool, native allocation failures included.
//! [`ngx_pstrdup`] keeps the allocator-agnostic form over [`NgxBytePool`],
//! which `NgxPool` implements; its callback-level fixture uses a controlled
//! `ngx_pnalloc` stub.

use crate::ngx_palloc::NgxSmallPoolError;
use crate::ngx_palloc_large::{NgxPool, NgxPoolAllocation};

/// Exact-size, unaligned byte allocation (`ngx_pnalloc`), as used by
/// `ngx_pstrdup`. Implemented by [`NgxPool`].
pub trait NgxBytePool {
    fn pnalloc(&mut self, requested_size: usize) -> Option<&mut [u8]>;
}

impl NgxBytePool for NgxPool {
    fn pnalloc(&mut self, requested_size: usize) -> Option<&mut [u8]> {
        let allocation = NgxPool::pnalloc(self, requested_size).ok()?;
        self.bytes_mut(allocation)
    }
}

/// `ngx_pstrdup(pool, src)` on the real pool: `ngx_pnalloc(src.len())`, then
/// an exact copy. Returns the allocation (the C pointer) or the pool error
/// (C returns NULL).
pub fn ngx_pstrdup_in(
    pool: &mut NgxPool,
    src: &[u8],
) -> Result<NgxPoolAllocation, NgxSmallPoolError> {
    let allocation = pool.pnalloc(src.len())?;
    pool.bytes_mut(allocation)
        .and_then(|b| b.get_mut(..src.len()))
        .expect("fresh allocation holds src.len() bytes")
        .copy_from_slice(src);
    Ok(allocation)
}

/// Allocate and duplicate exactly `src.len()` bytes in a caller-supplied pool.
/// A failed allocator returns `None`, matching the C NULL result. The returned
/// slice borrows from the pool, not from `src`; no terminating NUL is appended.
/// A short, contract-violating allocator result is rejected without mutation.
pub fn ngx_pstrdup<'pool, P: NgxBytePool + ?Sized>(
    pool: &'pool mut P,
    src: &[u8],
) -> Option<&'pool mut [u8]> {
    let allocated = pool.pnalloc(src.len())?;
    let target = allocated.get_mut(..src.len())?;
    target.copy_from_slice(src);
    Some(target)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAX_SOURCE: usize = 128;
    const POOL_LEN: usize = MAX_SOURCE + 4;

    struct FixturePool {
        bytes: [u8; POOL_LEN],
        fail: bool,
        request: Option<usize>,
        calls: usize,
    }

    impl FixturePool {
        fn new(fail: bool) -> Self {
            Self {
                bytes: [0xa5; POOL_LEN],
                fail,
                request: None,
                calls: 0,
            }
        }
    }

    impl NgxBytePool for FixturePool {
        fn pnalloc(&mut self, requested_size: usize) -> Option<&mut [u8]> {
            self.calls += 1;
            self.request = Some(requested_size);
            if self.fail || requested_size > MAX_SOURCE {
                return None;
            }
            Some(&mut self.bytes[..requested_size])
        }
    }

    fn decode(hex: &str) -> Vec<u8> {
        if hex == "-" {
            return Vec::new();
        }
        hex.as_bytes()
            .chunks_exact(2)
            .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
            .collect()
    }

    #[test]
    fn matches_unmodified_original_nginx_c() {
        let fixture = include_str!("../tests/fixtures/string_pstrdup.tsv");
        assert_eq!(fixture.lines().count(), 8192);
        for (index, line) in fixture.lines().enumerate() {
            let fields: Vec<&str> = line.split('\t').collect();
            assert_eq!(fields.len(), 7, "C fixture {index}");
            let input = decode(fields[0]);
            let fails = fields[1] == "1";
            let expected_success = fields[2] == "1";
            let expected_request: usize = fields[3].parse().unwrap();
            let expected_calls: usize = fields[4].parse().unwrap();
            let expected_bytes = decode(fields[5]);
            let expected_guard_ok = fields[6] == "1";

            let mut pool = FixturePool::new(fails);
            let result = ngx_pstrdup(&mut pool, &input);
            assert_eq!(result.is_some(), expected_success, "status {index}");
            if let Some(bytes) = result {
                assert_eq!(
                    &*bytes,
                    expected_bytes.as_slice(),
                    "duplicated bytes {index}"
                );
                assert_eq!(bytes.len(), input.len(), "exact allocation {index}");
            }
            assert_eq!(
                pool.request,
                Some(expected_request),
                "allocation request {index}"
            );
            assert_eq!(pool.calls, expected_calls, "allocation calls {index}");
            if expected_guard_ok {
                let unchanged_from = if expected_success { input.len() } else { 0 };
                assert!(
                    pool.bytes[unchanged_from..]
                        .iter()
                        .all(|byte| *byte == 0xa5),
                    "pool bytes outside duplicate changed, fixture {index}"
                );
            }
        }
    }

    #[test]
    fn failure_and_embedded_nul_are_preserved() {
        let mut pool = FixturePool::new(false);
        assert_eq!(&*ngx_pstrdup(&mut pool, b"a\0b").unwrap(), &b"a\0b"[..]);
        assert_eq!(pool.request, Some(3));
        assert_eq!(&pool.bytes[..5], b"a\0b\xa5\xa5");
        let mut fail = FixturePool::new(true);
        assert!(ngx_pstrdup(&mut fail, b"anything").is_none());
        assert_eq!(fail.request, Some(8));
        assert!(fail.bytes.iter().all(|byte| *byte == 0xa5));
    }

    #[test]
    fn short_allocator_result_is_rejected_without_writes() {
        struct ShortPool([u8; 1]);
        impl NgxBytePool for ShortPool {
            fn pnalloc(&mut self, _: usize) -> Option<&mut [u8]> {
                Some(&mut self.0)
            }
        }
        let mut pool = ShortPool([0xa5]);
        assert!(ngx_pstrdup(&mut pool, b"ab").is_none());
        assert_eq!(pool.0, [0xa5]);
        let mut empty = FixturePool::new(false);
        assert!(ngx_pstrdup(&mut empty, b"").unwrap().is_empty());
        assert_eq!(empty.request, Some(0));
    }

    #[test]
    fn real_pool_matches_4096_original_c_traces_with_injected_failures() {
        use crate::ngx_palloc::NgxAllocFaultPlan;

        fn render(a: NgxPoolAllocation) -> String {
            match a {
                NgxPoolAllocation::Small(v) => format!("S{}:{}", v.block(), v.offset()),
                NgxPoolAllocation::Large { slot, .. } => format!("L{slot}"),
            }
        }
        fn unhex(s: &str) -> Vec<u8> {
            if s == "-" {
                return Vec::new();
            }
            (0..s.len())
                .step_by(2)
                .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
                .collect()
        }

        let fixture = include_str!("../tests/fixtures/string_pstrdup_pool.tsv");
        let mut rows = 0;

        for (case, line) in fixture.lines().enumerate() {
            let c: Vec<&str> = line.split('\t').collect();
            assert_eq!(c.len(), 12, "fields {case}");
            let plan = if c[1] == "-" {
                NgxAllocFaultPlan::none()
            } else {
                NgxAllocFaultPlan::failing(c[1].split(';').map(|v| v.parse::<u64>().unwrap()))
            };
            let mut pool = match NgxPool::with_fault_plan(c[0].parse().unwrap(), plan) {
                Ok(pool) => pool,
                Err(NgxSmallPoolError::OutOfMemory) => {
                    assert_eq!(c[3], "NULL", "create {case}");
                    assert!(c[4..11].iter().all(|&f| f == "-"), "columns {case}");
                    assert_eq!(c[11], "1", "calls {case}");
                    rows += 1;
                    continue;
                }
                Err(e) => panic!("unexpected {e:?} {case}"),
            };
            assert_eq!(c[3], "OK", "create {case}");

            let mut dups = Vec::new();
            let mut out = Vec::new();
            for op in c[2].split(',') {
                let (kind, arg) = op.split_once(':').unwrap();
                let token = match kind {
                    "S" => {
                        let src = unhex(arg);
                        match ngx_pstrdup_in(&mut pool, &src) {
                            Ok(a) => {
                                dups.push((a, src));
                                render(a)
                            }
                            Err(NgxSmallPoolError::OutOfMemory) => "NULL".to_string(),
                            Err(e) => panic!("unexpected {e:?} {case}"),
                        }
                    }
                    "A" => match pool.palloc(arg.parse().unwrap()) {
                        Ok(a) => {
                            pool.bytes_mut(a).unwrap().fill(0x39);
                            render(a)
                        }
                        Err(NgxSmallPoolError::OutOfMemory) => "NULL".to_string(),
                        Err(e) => panic!("unexpected {e:?} {case}"),
                    },
                    other => panic!("unknown op {other} {case}"),
                };
                out.push(token);
            }
            assert_eq!(out.join(","), c[4], "operations {case}");

            let intact = dups
                .iter()
                .filter(|(a, src)| {
                    pool.bytes(*a).and_then(|b| b.get(..src.len())) == Some(&src[..])
                })
                .count();
            assert_eq!(
                format!("{intact}/{}", dups.len()),
                c[5],
                "duplicates {case}"
            );

            let states: Vec<String> = pool
                .block_states()
                .map(|(last, failed)| format!("{last}:{failed}"))
                .collect();
            let large: String = pool
                .large_states()
                .map(|live| if live { '1' } else { '0' })
                .collect();
            assert_eq!(pool.max_small().to_string(), c[6], "max {case}");
            assert_eq!(pool.block_count().to_string(), c[7], "blocks {case}");
            assert_eq!(pool.current_block().to_string(), c[8], "current {case}");
            assert_eq!(states.join(","), c[9], "states {case}");
            assert_eq!(
                if large.is_empty() { "-" } else { &large },
                c[10],
                "large {case}"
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
    fn byte_pool_trait_on_the_real_pool() {
        let mut pool = NgxPool::new(1024).unwrap();
        let copy = ngx_pstrdup(&mut pool, b"ab\0c").unwrap();
        assert_eq!(copy, b"ab\0c");
        assert_eq!(ngx_pstrdup(&mut pool, b"").unwrap(), b"");
    }
}
