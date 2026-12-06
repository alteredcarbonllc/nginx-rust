//! Byte-slice port of `ngx_explicit_memzero()` from `src/core/ngx_string.c`.
//!
//! The original C routine clears the requested bytes and then issues a
//! compiler memory barrier. A normal Rust `slice.fill(0)` can be eliminated
//! if the compiler proves the bytes are never read again. A volatile byte
//! store is used here to prevent such dead-store removal; the compiler fence
//! preserves the ordering constraint. This is a compiler-level guarantee,
//! not a guarantee that copies elsewhere, registers or physical memory
//! have been scrubbed.

use core::sync::atomic::{Ordering, compiler_fence};

/// Clear every byte, including embedded NULs. Empty slices are supported.
///
/// The sole unsafe operation is a volatile store through a live exclusive
/// byte reference. The caller cannot supply an invalid address through the
/// safe `&mut [u8]` API.
#[inline(never)]
pub fn ngx_explicit_memzero(buf: &mut [u8]) {
    for byte in buf.iter_mut() {
        // SAFETY: `byte` is a live, valid, exclusively borrowed u8. Writing
        // one byte through its pointer is in bounds and cannot alias another
        // element of this slice. Volatility prevents dead-store elimination.
        unsafe { core::ptr::write_volatile(byte as *mut u8, 0) };
    }
    compiler_fence(Ordering::SeqCst);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decode(hex: &str) -> Vec<u8> {
        hex.as_bytes()
            .chunks_exact(2)
            .map(|pair| u8::from_str_radix(core::str::from_utf8(pair).unwrap(), 16).unwrap())
            .collect()
    }

    #[test]
    fn matches_unmodified_original_nginx_c() {
        let fixtures = include_str!("../tests/fixtures/string_explicit_memzero.tsv");
        assert_eq!(fixtures.lines().count(), 8192);
        for (i, row) in fixtures.lines().enumerate() {
            let v: Vec<_> = row.split('\t').collect();
            assert_eq!(v.len(), 5, "fixture {i}");
            let total: usize = v[0].parse().unwrap();
            let offset: usize = v[1].parse().unwrap();
            let n: usize = v[2].parse().unwrap();
            let mut bytes = decode(v[3]);
            assert_eq!(bytes.len(), total, "fixture {i}");
            assert!(offset <= total && n <= total - offset, "fixture {i}");
            ngx_explicit_memzero(&mut bytes[offset..offset + n]);
            assert_eq!(bytes, decode(v[4]), "fixture {i}");
        }
    }

    #[test]
    fn clears_entire_buffer_and_preserves_outside_bytes() {
        let mut bytes = b"\x80\x01\x00secret\xff\xa5".to_vec();
        ngx_explicit_memzero(&mut bytes[3..9]);
        assert_eq!(
            bytes.as_slice(),
            &b"\x80\x01\x00\x00\x00\x00\x00\x00\x00\xff\xa5"[..]
        );
        ngx_explicit_memzero(&mut bytes);
        assert!(bytes.iter().all(|byte| *byte == 0));
        ngx_explicit_memzero(&mut []);
    }
}
