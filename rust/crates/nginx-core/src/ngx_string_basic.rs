//! Partial port of original `src/core/ngx_string.c`: seven byte-string functions.
//! NUL-terminated inputs are represented as byte slices with an implicit
//! trailing NUL. `n` in bounded C functions must refer to readable input.
//! Differential fixtures were generated from NGINX C on Linux x86_64.

#[inline]
fn lower(b: u8) -> u8 {
    if b.is_ascii_uppercase() { b | 0x20 } else { b }
}

#[inline]
fn upper(b: u8) -> u8 {
    if b.is_ascii_lowercase() { b & !0x20 } else { b }
}

#[inline]
fn terminated(data: &[u8], index: usize) -> u8 {
    data.get(index).copied().unwrap_or(0)
}

pub fn ngx_strlow(data: &[u8]) -> Vec<u8> {
    data.iter().copied().map(lower).collect()
}

pub fn ngx_strnlen(data: &[u8], n: usize) -> usize {
    data.iter()
        .take(n)
        .position(|&b| b == 0)
        .unwrap_or(n.min(data.len()))
}

pub fn ngx_strcasecmp(left: &[u8], right: &[u8]) -> isize {
    let mut i = 0;
    loop {
        let a = lower(terminated(left, i));
        let b = lower(terminated(right, i));
        if a != b {
            return isize::from(a) - isize::from(b);
        }
        if a == 0 {
            return 0;
        }
        i += 1;
    }
}

pub fn ngx_strncasecmp(left: &[u8], right: &[u8], n: usize) -> isize {
    for i in 0..n {
        let a = lower(terminated(left, i));
        let b = lower(terminated(right, i));
        if a != b {
            return isize::from(a) - isize::from(b);
        }
        if a == 0 {
            return 0;
        }
    }
    0
}

/// Unlike C, rejects an `n` beyond either input instead of reading out of bounds.
pub fn ngx_rstrncmp(left: &[u8], right: &[u8], n: usize) -> Option<isize> {
    if n > left.len() || n > right.len() {
        return None;
    }
    for i in (0..n).rev() {
        if left[i] != right[i] {
            return Some(isize::from(left[i]) - isize::from(right[i]));
        }
    }
    Some(0)
}

/// Unlike C, rejects an `n` beyond either input instead of reading out of bounds.
pub fn ngx_rstrncasecmp(left: &[u8], right: &[u8], n: usize) -> Option<isize> {
    if n > left.len() || n > right.len() {
        return None;
    }
    for i in (0..n).rev() {
        let a = upper(left[i]);
        let b = upper(right[i]);
        if a != b {
            return Some(isize::from(a) - isize::from(b));
        }
    }
    Some(0)
}

/// NGINX's lexicographic comparison. The underlying C `memcmp()` only
/// guarantees the result's sign, not its magnitude. The Rust version
/// returns the difference between the first mismatching bytes.
pub fn ngx_memn2cmp(left: &[u8], right: &[u8]) -> isize {
    for (&a, &b) in left.iter().zip(right) {
        if a != b {
            return isize::from(a) - isize::from(b);
        }
    }
    match left.len().cmp(&right.len()) {
        std::cmp::Ordering::Less => -1,
        std::cmp::Ordering::Equal => 0,
        std::cmp::Ordering::Greater => 1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hexdecode(hex: &str) -> Vec<u8> {
        if hex == "-" {
            return vec![];
        }
        hex.as_bytes()
            .chunks_exact(2)
            .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
            .collect()
    }

    #[test]
    fn matches_nginx_c_vectors() {
        let data = include_str!("../tests/fixtures/string_basic.tsv");
        let mut count = 0;
        for (i, line) in data.lines().enumerate() {
            let f: Vec<_> = line.split('\t').collect();
            assert_eq!(f.len(), 10, "fixture {i}");
            let a = hexdecode(f[0]);
            let b = hexdecode(f[1]);
            let n: usize = f[2].parse().unwrap();
            let lower_hex = if f[3] == "-" { vec![] } else { hexdecode(f[3]) };
            let expected: Vec<isize> = f[4..].iter().map(|v| v.parse().unwrap()).collect();
            let actual = [
                ngx_strnlen(&a, a.len()) as isize,
                ngx_strcasecmp(&a, &b),
                ngx_strncasecmp(&a, &b, n),
                ngx_rstrncmp(&a, &b, n).expect("valid n"),
                ngx_rstrncasecmp(&a, &b, n).expect("valid n"),
                ngx_memn2cmp(&a, &b),
            ];
            assert_eq!(ngx_strlow(&a), lower_hex, "strlow fixture {i}");
            assert_eq!(
                &actual[..5],
                &expected[..5],
                "fixture {i}, exact comparisons"
            );
            assert_eq!(
                actual[5].signum(),
                expected[5].signum(),
                "fixture {i}, ngx_memn2cmp ordering"
            );
            count += 1;
        }
        assert!(count >= 6000);
    }

    #[test]
    fn bounded_reverse_compare_rejects_short_buffers() {
        assert_eq!(ngx_rstrncmp(b"a", b"b", 2), None);
        assert_eq!(ngx_rstrncasecmp(b"a", b"b", 2), None);
    }
}
