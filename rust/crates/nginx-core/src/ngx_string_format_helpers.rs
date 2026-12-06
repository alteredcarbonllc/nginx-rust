//! `ngx_sprintf_num()` and `ngx_sprintf_str()` from original `ngx_string.c`.
//! These two C-local helpers underpin the NGINX formatting family.
//! This is a byte-oriented, bounded compatibility layer, not Rust `format!`.
//! On valid C contracts it is differential-tested on Linux x86_64.

/// NGINX format mode: 0 decimal/plain, 1 lower-case hex, all others upper hex.
/// Returns the end-pointer offset into the destination, not the required size.
pub fn ngx_sprintf_num(
    dst: &mut [u8],
    mut number: u64,
    zero: u8,
    hexadecimal: usize,
    width: usize,
) -> usize {
    let radix: u64 = if hexadecimal == 0 { 10 } else { 16 };
    let alphabet = if hexadecimal == 1 {
        b"0123456789abcdef"
    } else {
        b"0123456789ABCDEF"
    };
    let mut digits = [0u8; 20];
    let mut begin = digits.len();
    loop {
        begin -= 1;
        let d = (number % radix) as usize;
        digits[begin] = if hexadecimal == 0 {
            b'0' + d as u8
        } else {
            alphabet[d]
        };
        number /= radix;
        if number == 0 {
            break;
        }
    }
    let needed = digits.len() - begin;
    let pad = width.saturating_sub(needed).min(dst.len());
    dst[..pad].fill(zero);
    let copy_len = needed.min(dst.len() - pad);
    dst[pad..pad + copy_len].copy_from_slice(&digits[begin..begin + copy_len]);
    pad + copy_len
}

/// NGINX's `(size_t)-1` means an implicitly terminated C string (`None`).
/// An explicit length (`Some`) permits embedded NUL. `None` treats the slice
/// boundary as a virtual NUL. Rejects reads beyond an explicit Rust slice.
/// Returns the destination offset; hex modes emit full byte pairs only.
pub fn ngx_sprintf_str(
    dst: &mut [u8],
    src: &[u8],
    len: Option<usize>,
    hexadecimal: usize,
) -> Option<usize> {
    let bytes = match len {
        Some(count) => src.get(..count)?,
        None => &src[..src.iter().position(|&b| b == 0).unwrap_or(src.len())],
    };
    if hexadecimal == 0 {
        let count = bytes.len().min(dst.len());
        dst[..count].copy_from_slice(&bytes[..count]);
        return Some(count);
    }
    let alphabet = if hexadecimal == 1 {
        b"0123456789abcdef"
    } else {
        b"0123456789ABCDEF"
    };
    let pairs = bytes.len().min(dst.len() / 2);
    for (i, &byte) in bytes[..pairs].iter().enumerate() {
        dst[i * 2] = alphabet[usize::from(byte >> 4)];
        dst[i * 2 + 1] = alphabet[usize::from(byte & 15)];
    }
    Some(pairs * 2)
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn matches_original_nginx_c() {
        let fixtures = include_str!("../tests/fixtures/string_format_helpers.tsv");
        assert_eq!(fixtures.lines().count(), 8192);
        for (i, line) in fixtures.lines().enumerate() {
            let f: Vec<_> = line.split('\t').collect();
            assert_eq!(f.len(), 11, "C fixture {i}");
            let number: u64 = f[0].parse().unwrap();
            let pad: u8 = f[1].parse().unwrap();
            let mode: usize = f[2].parse().unwrap();
            let width: usize = f[3].parse().unwrap();
            let cap: usize = f[4].parse().unwrap();
            let src = decode(f[5]);
            let c_len: usize = f[6].parse().unwrap();
            let len = if c_len == usize::MAX {
                None
            } else {
                Some(c_len)
            };
            let expected_num = decode(f[7]);
            let expected_num_end: usize = f[8].parse().unwrap();
            let expected_str = decode(f[9]);
            let expected_str_end: usize = f[10].parse().unwrap();

            let mut dst = vec![0xa5; cap + 2];
            let end = ngx_sprintf_num(&mut dst[..cap], number, pad, mode, width);
            assert_eq!(end, expected_num_end, "number end offset, fixture {i}");
            assert_eq!(
                &dst[..end],
                expected_num.as_slice(),
                "number bytes, fixture {i}"
            );
            assert_eq!(&dst[cap..], &[0xa5, 0xa5], "number guard, fixture {i}");
            dst.fill(0xa5);
            let end = ngx_sprintf_str(&mut dst[..cap], &src, len, mode)
                .expect("valid C string/length contract");
            assert_eq!(end, expected_str_end, "string end offset, fixture {i}");
            assert_eq!(
                &dst[..end],
                expected_str.as_slice(),
                "string bytes, fixture {i}"
            );
            assert_eq!(&dst[cap..], &[0xa5, 0xa5], "string guard, fixture {i}");
        }
    }

    #[test]
    fn hex_requires_full_pairs_and_bounded_source() {
        let mut dst = [0xa5; 5];
        assert_eq!(ngx_sprintf_str(&mut dst, b"\xff\0x", Some(3), 1), Some(4));
        assert_eq!(&dst, b"ff00\xa5");
        assert_eq!(ngx_sprintf_str(&mut dst, b"ab", Some(3), 0), None);
        assert_eq!(ngx_sprintf_str(&mut dst, b"ab\0cd", None, 0), Some(2));
    }

    #[test]
    fn numerical_width_and_truncation() {
        let mut dst = [0xa5; 3];
        assert_eq!(ngx_sprintf_num(&mut dst, 42, b'0', 0, 6), 3);
        assert_eq!(dst, *b"000");
        assert_eq!(ngx_sprintf_num(&mut dst, 255, b' ', 2, 0), 2);
        assert_eq!(&dst[..2], b"FF");
        assert_eq!(ngx_sprintf_num(&mut [], u64::MAX, b'0', 0, usize::MAX), 0);
    }
}
