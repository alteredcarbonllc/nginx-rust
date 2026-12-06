//! Differential port of `src/core/ngx_string.c::ngx_escape_uri`.
//! `mode` is 0..=7, corresponding to NGINX's `NGX_ESCAPE_*` constants.
//! The original C API returns an escape count when `dst == NULL` and an end
//! pointer otherwise; this safe Rust API exposes the two operations separately.

const MAPS: [[u32; 8]; 8] = [
    [
        0xffffffff, 0xd000002d, 0x50000000, 0xb8000001, 0xffffffff, 0xffffffff, 0xffffffff,
        0xffffffff,
    ],
    [
        0xffffffff, 0xd800086d, 0x50000000, 0xb8000001, 0xffffffff, 0xffffffff, 0xffffffff,
        0xffffffff,
    ],
    [
        0xffffffff, 0xfc009fff, 0x78000001, 0xb8000001, 0xffffffff, 0xffffffff, 0xffffffff,
        0xffffffff,
    ],
    [
        0xffffffff, 0x500000ad, 0x50000000, 0xb8000001, 0xffffffff, 0xffffffff, 0xffffffff,
        0xffffffff,
    ],
    [
        0xffffffff, 0x50000085, 0x50000000, 0xd8000001, 0xffffffff, 0xffffffff, 0xffffffff,
        0xffffffff,
    ],
    [
        0xffffffff, 0x00000021, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000,
        0x00000000,
    ],
    [
        0xffffffff, 0x00000021, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000,
        0x00000000,
    ],
    [
        0xffffffff, 0x20000801, 0x00000000, 0x80000000, 0xffffffff, 0xffffffff, 0xffffffff,
        0xffffffff,
    ],
];
const PREFIX: [u8; 8] = [b'%', b'%', b'%', b'%', b'%', b'%', b'%', b'+'];
const HEX: &[u8; 16] = b"0123456789ABCDEF";

#[inline]
fn escaped(byte: u8, map: &[u32; 8]) -> bool {
    (map[(byte >> 5) as usize] & (1u32 << (byte & 31))) != 0
}

/// Number of characters escaped in NGINX's size-query (`dst == NULL`) mode.
/// Returns `None` for an invalid `NGX_ESCAPE_*` mode (undefined for the C API).
pub fn ngx_escape_uri_count(data: &[u8], mode: usize) -> Option<usize> {
    let map = MAPS.get(mode)?;
    Some(data.iter().filter(|&&b| escaped(b, map)).count())
}

/// NGINX URI escaping; returns None if the mode is invalid or output allocation
/// fails. For valid inputs and available memory, preserves NGINX's byte output.
pub fn ngx_escape_uri(data: &[u8], mode: usize) -> Option<Vec<u8>> {
    let map = MAPS.get(mode)?;
    let prefix = *PREFIX.get(mode)?;
    let escapes = data.iter().filter(|&&b| escaped(b, map)).count();
    let extra = escapes.checked_mul(2)?;
    let output_len = data.len().checked_add(extra)?;
    let mut output = Vec::new();
    output.try_reserve_exact(output_len).ok()?;
    for &byte in data {
        if escaped(byte, map) {
            output.push(prefix);
            output.push(HEX[(byte >> 4) as usize]);
            output.push(HEX[(byte & 0x0f) as usize]);
        } else {
            output.push(byte);
        }
    }
    Some(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hexdecode(text: &str) -> Vec<u8> {
        if text == "-" {
            return Vec::new();
        }
        text.as_bytes()
            .chunks_exact(2)
            .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
            .collect()
    }

    #[test]
    fn matches_original_nginx_c() {
        let fixture = include_str!("../tests/fixtures/escape_uri.tsv");
        let mut count = 0;
        let mut modes = [0usize; 8];
        for (i, row) in fixture.lines().enumerate() {
            let cells: Vec<_> = row.split('\t').collect();
            assert_eq!(cells.len(), 4, "fixture {i}");
            let mode: usize = cells[0].parse().unwrap();
            assert!(mode < 8, "fixture {i}");
            let input = hexdecode(cells[1]);
            let expected_count: usize = cells[2].parse().unwrap();
            let expected_output = hexdecode(cells[3]);
            assert_eq!(
                ngx_escape_uri_count(&input, mode),
                Some(expected_count),
                "count fixture {i}"
            );
            assert_eq!(
                ngx_escape_uri(&input, mode),
                Some(expected_output),
                "bytes fixture {i}"
            );
            modes[mode] += 1;
            count += 1;
        }
        assert_eq!(count, 8192);
        assert_eq!(modes, [1024; 8]);
    }

    #[test]
    fn rejects_out_of_range_modes_without_undefined_behavior() {
        assert_eq!(ngx_escape_uri_count(b"abc", 8), None);
        assert_eq!(ngx_escape_uri(b"abc", usize::MAX), None);
    }

    #[test]
    fn preserves_mail_xtext_prefix() {
        assert_eq!(ngx_escape_uri(b"a+b=c", 7), Some(b"a+2Bb+3Dc".to_vec()));
        assert_eq!(ngx_escape_uri(b"a+b=c", 6), Some(b"a+b=c".to_vec()));
    }
}
