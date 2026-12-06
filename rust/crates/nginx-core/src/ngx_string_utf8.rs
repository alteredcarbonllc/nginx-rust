//! Partial port of `src/core/ngx_string.c`: NGINX UTF-8 functions.
//! This is a C-compatibility interface, **not** Rust's strict Unicode decoder.
//! The C decoder accepts any continuation byte >= 0x80; it does not require
//! the `10xxxxxx` prefix. Changes are deferred in NRS-012.

const INVALID: u32 = 0xffff_ffff;
const INCOMPLETE: u32 = 0xffff_fffe;

/// Returns `(NGINX code point or sentinel, bytes consumed)`.
/// The C function requires a readable first byte and `n >= 1`. `None` is
/// returned outside those preconditions; Rust never performs a zero-length read.
pub fn ngx_utf8_decode(data: &[u8]) -> Option<(u32, usize)> {
    let first = u32::from(*data.first()?);
    let (mut u, required, valid) = if first >= 0xf8 {
        return Some((INVALID, 1));
    } else if first >= 0xf0 {
        (first & 0x07, 3, 0xffff)
    } else if first >= 0xe0 {
        (first & 0x0f, 2, 0x7ff)
    } else if first >= 0xc2 {
        (first & 0x1f, 1, 0x7f)
    } else {
        return Some((INVALID, 1));
    };
    if data.len() - 1 < required {
        return Some((INCOMPLETE, 0));
    }
    let mut consumed = 1;
    for _ in 0..required {
        let byte = u32::from(data[consumed]);
        consumed += 1;
        if byte < 0x80 {
            return Some((INVALID, consumed));
        }
        u = (u << 6) | (byte & 0x3f);
    }
    Some((if u > valid { u } else { INVALID }, consumed))
}

/// C-compatible number of UTF-8 characters, or original byte length on error.
pub fn ngx_utf8_length(data: &[u8]) -> usize {
    let mut pos = 0;
    let mut count = 0;
    while pos < data.len() {
        if data[pos] < 0x80 {
            pos += 1;
        } else {
            let (value, consumed) = ngx_utf8_decode(&data[pos..]).expect("nonempty suffix");
            if value > 0x10ffff {
                return data.len();
            }
            pos += consumed;
        }
        count += 1;
    }
    count
}

/// C-compatible output bytes including NUL for `n > 0`, empty for `n == 0`.
/// The C `n` counter decreases once per iteration, not once per UTF-8 byte;
/// this intentionally preserves its observable copying behavior (NRS-014).
/// An implicit trailing NUL is available after the Rust input slice.
pub fn ngx_utf8_cpystrn(data: &[u8], n: usize) -> Vec<u8> {
    if n == 0 {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut pos = 0;
    let mut remaining = n;
    while remaining > 1 {
        remaining -= 1;
        let c = data.get(pos).copied().unwrap_or(0);
        if c < 0x80 {
            out.push(c);
            if c == 0 {
                return out;
            }
            pos += 1;
            continue;
        }
        let (decoded, consumed) = ngx_utf8_decode(&data[pos..]).expect("nonempty suffix");
        if decoded > 0x10ffff {
            break;
        }
        out.extend_from_slice(&data[pos..pos + consumed]);
        pos += consumed;
    }
    out.push(0);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    fn unhex(hex: &str) -> Vec<u8> {
        if hex == "-" {
            return Vec::new();
        }
        hex.as_bytes()
            .chunks_exact(2)
            .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
            .collect()
    }
    #[test]
    fn matches_original_nginx_c() {
        let reference = include_str!("../tests/fixtures/string_utf8.tsv");
        let mut count = 0;
        for (i, line) in reference.lines().enumerate() {
            let f: Vec<_> = line.split('\t').collect();
            assert_eq!(f.len(), 7, "fixture {i}");
            let data = unhex(f[0]);
            let cap: usize = f[1].parse().unwrap();
            let decoded = ngx_utf8_decode(&data);
            if f[2] == "NONE" {
                assert_eq!(decoded, None, "fixture {i} decode");
            } else {
                let actual = decoded.expect("nonempty input");
                assert_eq!(actual.0, f[2].parse::<u32>().unwrap(), "fixture {i} code");
                assert_eq!(
                    actual.1,
                    f[3].parse::<usize>().unwrap(),
                    "fixture {i} cursor"
                );
            }
            assert_eq!(
                ngx_utf8_length(&data),
                f[4].parse::<usize>().unwrap(),
                "fixture {i} length"
            );
            let copied = ngx_utf8_cpystrn(&data, cap);
            let offset = if cap == 0 { 0 } else { copied.len() - 1 };
            assert_eq!(
                offset,
                f[5].parse::<usize>().unwrap(),
                "fixture {i} copy offset"
            );
            assert_eq!(copied, unhex(f[6]), "fixture {i} copied bytes");
            count += 1;
        }
        assert!(count >= 7000);
    }
    #[test]
    fn invalid_zero_length_input_is_safe() {
        assert_eq!(ngx_utf8_decode(&[]), None);
        assert_eq!(ngx_utf8_cpystrn(b"some", 0), Vec::<u8>::new());
    }
    #[test]
    fn preserves_nonstandard_continuation_behavior() {
        assert_eq!(ngx_utf8_decode(b"\xc2\xff"), Some((0xbf, 2)));
    }
}
