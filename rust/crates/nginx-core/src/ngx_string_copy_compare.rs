//! Differential port of `ngx_cpystrn`, `ngx_dns_strcmp` and `ngx_filename_cmp`
//! from `src/core/ngx_string.c` (Linux x86_64; C locale).
//! NUL-terminated C inputs are represented by slices with an implicit trailing
//! NUL. Additional bytes after an embedded NUL are ignored by the C routines.

#[inline]
fn nul_at(input: &[u8], index: usize) -> u8 {
    input.get(index).copied().unwrap_or(0)
}

#[inline]
fn ascii_lower(byte: u8) -> u8 {
    byte.to_ascii_lowercase()
}

/// Copy up to `n - 1` source bytes into `dst`, always terminating with NUL if
/// `n > 0`. Returns the offset of the end pointer from NGINX's C function.
/// Returns `None` instead of writing beyond the supplied destination slice.
pub fn ngx_cpystrn(dst: &mut [u8], src: &[u8], n: usize) -> Option<usize> {
    if n > dst.len() {
        return None;
    }
    if n == 0 {
        return Some(0);
    }
    for (index, destination) in dst.iter_mut().enumerate().take(n - 1) {
        let byte = nul_at(src, index);
        *destination = byte;
        if byte == 0 {
            return Some(index);
        }
    }
    dst[n - 1] = 0;
    Some(n - 1)
}

/// Case-fold ASCII A-Z and order `.` as space, preserving NGINX's DNS sort.
pub fn ngx_dns_strcmp(left: &[u8], right: &[u8]) -> isize {
    let mut i = 0;
    loop {
        let mut a = ascii_lower(nul_at(left, i));
        let mut b = ascii_lower(nul_at(right, i));
        if a == b {
            if a == 0 {
                return 0;
            }
            i += 1;
            continue;
        }
        if a == b'.' {
            a = b' ';
        }
        if b == b'.' {
            b = b' ';
        }
        return a as isize - b as isize;
    }
}

/// Compare at most `n` bytes, treating `/` as below other non-NUL bytes.
/// `caseless_filesystem` mirrors the compile-time NGINX configuration macro
/// `NGX_HAVE_CASELESS_FILESYSTEM`. Caseless comparisons are C-locale ASCII
/// folds; other locales need their own compatibility test matrix.
pub fn ngx_filename_cmp(left: &[u8], right: &[u8], n: usize, caseless_filesystem: bool) -> isize {
    for i in 0..n {
        let mut a = nul_at(left, i);
        let mut b = nul_at(right, i);
        if caseless_filesystem {
            a = ascii_lower(a);
            b = ascii_lower(b);
        }
        if a == b {
            if a == 0 {
                return 0;
            }
            continue;
        }
        if a == 0 || b == 0 {
            return a as isize - b as isize;
        }
        if a == b'/' {
            a = 0;
        }
        if b == b'/' {
            b = 0;
        }
        return a as isize - b as isize;
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hexdecode(data: &str) -> Vec<u8> {
        if data == "-" {
            return Vec::new();
        }
        data.as_bytes()
            .chunks_exact(2)
            .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
            .collect()
    }

    #[test]
    fn matches_original_nginx_c() {
        let fixture = include_str!("../tests/fixtures/string_copy_compare.tsv");
        let mut count = 0usize;
        for (index, line) in fixture.lines().enumerate() {
            let c: Vec<&str> = line.split('\t').collect();
            assert_eq!(c.len(), 8, "C fixture {index}");
            let left = hexdecode(c[0]);
            let right = hexdecode(c[1]);
            let n: usize = c[2].parse().unwrap();
            let offset: usize = c[3].parse().unwrap();
            let expected_buf = hexdecode(c[4]);
            let expected_dns: isize = c[5].parse().unwrap();
            let expected_file: isize = c[6].parse().unwrap();
            let expected_file_caseless: isize = c[7].parse().unwrap();
            let mut dst = vec![0xa5; n + 4];
            let actual_offset = ngx_cpystrn(&mut dst, &left, n).expect("valid capacity");
            assert_eq!(
                actual_offset, offset,
                "copy pointer offset, fixture {index}"
            );
            assert_eq!(dst, expected_buf, "copy buffer and guard, fixture {index}");
            assert_eq!(ngx_dns_strcmp(&left, &right), expected_dns, "DNS {index}");
            assert_eq!(
                ngx_filename_cmp(&left, &right, n, false),
                expected_file,
                "file {index}"
            );
            assert_eq!(
                ngx_filename_cmp(&left, &right, n, true),
                expected_file_caseless,
                "caseless file {index}"
            );
            count += 1;
        }
        assert_eq!(count, 8192);
    }

    #[test]
    fn copy_bounds_and_nul_terminator() {
        let mut dst = [0xa5; 5];
        assert_eq!(ngx_cpystrn(&mut dst, b"abc", 0), Some(0));
        assert_eq!(dst, [0xa5; 5]);
        assert_eq!(ngx_cpystrn(&mut dst, b"ab", 6), None);
        assert_eq!(dst, [0xa5; 5]);
        assert_eq!(ngx_cpystrn(&mut dst, b"ab\0z", 5), Some(2));
        assert_eq!(dst, [b'a', b'b', 0, 0xa5, 0xa5]);
        assert_eq!(ngx_cpystrn(&mut dst, b"abcdz", 3), Some(2));
        assert_eq!(&dst[..3], b"ab\0");
    }

    #[test]
    fn special_sort_order_and_case_modes() {
        assert!(ngx_dns_strcmp(b"x.y", b"x-y") < 0);
        assert_eq!(ngx_dns_strcmp(b"ABC\0z", b"abc\0X"), 0);
        assert!(ngx_filename_cmp(b"a/b", b"a-b", 3, false) < 0);
        assert_ne!(ngx_filename_cmp(b"ABC", b"abc", 3, false), 0);
        assert_eq!(ngx_filename_cmp(b"ABC", b"abc", 3, true), 0);
        assert!(ngx_filename_cmp(b"\xff", b"\x80", 1, true) > 0);
    }
}
