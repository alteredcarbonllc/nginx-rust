//! Byte-preserving port of `ngx_pstrdup()` from `src/core/ngx_string.c`.
//! The original requests `src->len` bytes from `ngx_pnalloc()`, returns NULL
//! if allocation fails, and copies exactly that many bytes without appending
//! a NUL. The Rust allocator is injected until `ngx_palloc.c` is ported.
//! Differential vectors run the **unchanged C function** with a controlled
//! `ngx_pnalloc` test stub on Linux x86_64.

/// Minimal safe NGINX pool-allocation contract for an exact-size byte region.
/// Integration with the real Rust pool allocator and pool lifetime will follow
/// when `ngx_palloc.c` is ported; this trait is not itself a pool implementation.
pub trait NgxBytePool {
    fn pnalloc(&mut self, requested_size: usize) -> Option<&mut [u8]>;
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
}
