//! Four substring-search routines from `src/core/ngx_string.c`.
//! `haystack` and `needle` are byte slices; the first NUL ends a C-string
//! argument, while the bounded `ngx_strlcasestrn` searches raw bytes.
//! Invalid C pointer/length preconditions are not replicated in Rust.

#[inline]
fn lower(value: u8) -> u8 {
    if value.is_ascii_uppercase() {
        value | 0x20
    } else {
        value
    }
}

fn c_string(bytes: &[u8]) -> &[u8] {
    &bytes[..bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len())]
}

fn search(haystack: &[u8], needle: &[u8], ignore_case: bool) -> Option<usize> {
    if needle.is_empty() {
        return None;
    }
    haystack.windows(needle.len()).position(|window| {
        window.iter().zip(needle).all(|(&a, &b)| {
            if ignore_case {
                lower(a) == lower(b)
            } else {
                a == b
            }
        })
    })
}

/// Case-sensitive substring search, bounded by a maximum C-string byte count.
pub fn ngx_strnstr(haystack: &[u8], needle: &[u8], max_len: usize) -> Option<usize> {
    let needle = c_string(needle);
    let haystack = c_string(haystack);
    search(&haystack[..haystack.len().min(max_len)], needle, false)
}

/// Case-sensitive substring search in a NUL-terminated string.
/// NGINX's C `n` equals the needle length minus one; this interface derives it.
pub fn ngx_strstrn(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    search(c_string(haystack), c_string(needle), false)
}

/// ASCII case-insensitive substring search in a NUL-terminated string.
/// On Linux x86_64, C's `char *s2` sign-extends the first needle byte;
/// a leading byte >= 0x80 therefore cannot match an `u_char` from the input.
/// Preserve this behavior until the separate post-port hardening phase.
pub fn ngx_strcasestrn(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    let needle = c_string(needle);
    if needle.first().is_some_and(|&b| b >= 0x80) {
        return None;
    }
    search(c_string(haystack), needle, true)
}

/// ASCII case-insensitive bounded search. `bound` is an offset from the start
/// of `haystack`, corresponding to NGINX's `last` pointer. An invalid bound is
/// rejected instead of evaluating invalid C pointer arithmetic (`last -= n`).
pub fn ngx_strlcasestrn(haystack: &[u8], needle: &[u8], bound: usize) -> Option<usize> {
    let needle = c_string(needle);
    if needle.is_empty() || bound > haystack.len() || needle.len() - 1 > bound {
        return None;
    }
    search(&haystack[..bound], needle, true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decode(hex: &str) -> Vec<u8> {
        if hex == "-" {
            return vec![];
        }
        hex.as_bytes()
            .chunks_exact(2)
            .map(|p| u8::from_str_radix(std::str::from_utf8(p).unwrap(), 16).unwrap())
            .collect()
    }

    #[test]
    fn matches_original_nginx_c() {
        let fixture = include_str!("../tests/fixtures/string_search.tsv");
        let mut count = 0;
        for (i, line) in fixture.lines().enumerate() {
            let cols: Vec<_> = line.split('\t').collect();
            assert_eq!(cols.len(), 8, "fixture {i}");
            let haystack = decode(cols[0]);
            let needle = decode(cols[1]);
            let limit: usize = cols[2].parse().unwrap();
            let bound: usize = cols[3].parse().unwrap();
            let expected: Vec<isize> = cols[4..].iter().map(|v| v.parse().unwrap()).collect();
            let wrap = |v: Option<usize>| v.map(|n| n as isize).unwrap_or(-1);
            let actual = [
                wrap(ngx_strnstr(&haystack, &needle, limit)),
                wrap(ngx_strstrn(&haystack, &needle)),
                wrap(ngx_strcasestrn(&haystack, &needle)),
                wrap(ngx_strlcasestrn(&haystack, &needle, bound)),
            ];
            assert_eq!(
                actual.as_slice(),
                expected.as_slice(),
                "fixture {i}: {} {} limit {limit} bound {bound}",
                cols[0],
                cols[1]
            );
            count += 1;
        }
        assert!(count >= 6000, "too few reference vectors");
    }

    #[test]
    fn invalid_bounded_inputs_are_safe() {
        assert_eq!(ngx_strlcasestrn(b"ab", b"abcde", 2), None);
        assert_eq!(ngx_strlcasestrn(b"ab", b"a", 3), None);
        assert_eq!(ngx_strlcasestrn(b"ab", b"", 2), None);
        assert_eq!(ngx_strlcasestrn(b"ab", b"a", 0), None);
    }

    #[test]
    fn bounded_search_can_see_past_embedded_nul() {
        assert_eq!(ngx_strlcasestrn(b"a\0BC", b"bc", 4), Some(2));
        assert_eq!(ngx_strcasestrn(b"a\0BC", b"bc"), None);
    }

    #[test]
    fn signed_char_first_needle_byte_matches_linux_c() {
        assert_eq!(ngx_strcasestrn(b"\xff", b"\xff"), None);
        assert_eq!(ngx_strlcasestrn(b"\xff", b"\xff", 1), Some(0));
    }
}
