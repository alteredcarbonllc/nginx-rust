//! Partial port of `src/core/ngx_string.c`: hex dump, Base64 and Base64URL.
//! NGINX's decoder stops at the *first* '=' and ignores subsequent bytes,
//! even if they are malformed. This is intentionally preserved until
//! post-port compatibility/security review (NRS-011).

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Base64Error;

const HEX: &[u8; 16] = b"0123456789abcdef";
const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
const B64URL: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

pub fn ngx_hex_dump(data: &[u8]) -> Vec<u8> {
    let mut output = Vec::with_capacity(data.len().saturating_mul(2));
    for &byte in data {
        output.push(HEX[usize::from(byte >> 4)]);
        output.push(HEX[usize::from(byte & 15)]);
    }
    output
}

fn encode(data: &[u8], basis: &[u8; 64], padding: bool) -> Vec<u8> {
    let mut output = Vec::new();
    let mut chunks = data.chunks_exact(3);
    for chunk in &mut chunks {
        output.push(basis[usize::from(chunk[0] >> 2)]);
        output.push(basis[usize::from(((chunk[0] & 3) << 4) | (chunk[1] >> 4))]);
        output.push(basis[usize::from(((chunk[1] & 15) << 2) | (chunk[2] >> 6))]);
        output.push(basis[usize::from(chunk[2] & 63)]);
    }
    match chunks.remainder() {
        [] => {}
        [one] => {
            let one = *one;
            output.push(basis[usize::from(one >> 2)]);
            output.push(basis[usize::from((one & 3) << 4)]);
            if padding {
                output.extend_from_slice(b"==");
            }
        }
        [one, two] => {
            let (one, two) = (*one, *two);
            output.push(basis[usize::from(one >> 2)]);
            output.push(basis[usize::from(((one & 3) << 4) | (two >> 4))]);
            output.push(basis[usize::from((two & 15) << 2)]);
            if padding {
                output.push(b'=');
            }
        }
        _ => unreachable!(),
    }
    output
}

pub fn ngx_encode_base64(data: &[u8]) -> Vec<u8> {
    encode(data, B64, true)
}

pub fn ngx_encode_base64url(data: &[u8]) -> Vec<u8> {
    encode(data, B64URL, false)
}

fn decode_digit(byte: u8, url: bool) -> Option<u8> {
    match byte {
        b'A'..=b'Z' => Some(byte - b'A'),
        b'a'..=b'z' => Some(byte - b'a' + 26),
        b'0'..=b'9' => Some(byte - b'0' + 52),
        b'+' if !url => Some(62),
        b'/' if !url => Some(63),
        b'-' if url => Some(62),
        b'_' if url => Some(63),
        _ => None,
    }
}

fn decode(data: &[u8], url: bool) -> Result<Vec<u8>, Base64Error> {
    // Match NGINX: everything after the first '=' is ignored, even garbage.
    let end = data.iter().position(|&b| b == b'=').unwrap_or(data.len());
    let mut digits = Vec::with_capacity(end);
    for &byte in &data[..end] {
        digits.push(decode_digit(byte, url).ok_or(Base64Error)?);
    }
    if digits.len() % 4 == 1 {
        return Err(Base64Error);
    }
    let mut output = Vec::new();
    let mut chunks = digits.chunks_exact(4);
    for c in &mut chunks {
        output.push((c[0] << 2) | (c[1] >> 4));
        output.push((c[1] << 4) | (c[2] >> 2));
        output.push((c[2] << 6) | c[3]);
    }
    match chunks.remainder() {
        [] => {}
        [first, second] => output.push((*first << 2) | (*second >> 4)),
        [first, second, third] => {
            output.push((*first << 2) | (*second >> 4));
            output.push((*second << 4) | (*third >> 2));
        }
        _ => return Err(Base64Error),
    }
    Ok(output)
}

pub fn ngx_decode_base64(data: &[u8]) -> Result<Vec<u8>, Base64Error> {
    decode(data, false)
}

pub fn ngx_decode_base64url(data: &[u8]) -> Result<Vec<u8>, Base64Error> {
    decode(data, true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn to_hex(bytes: &[u8]) -> String {
        if bytes.is_empty() {
            return "-".to_string();
        }
        use std::fmt::Write as _;
        let mut output = String::with_capacity(bytes.len().saturating_mul(2));
        for b in bytes {
            write!(&mut output, "{b:02x}").expect("writing to String cannot fail");
        }
        output
    }
    fn from_hex(hex: &str) -> Vec<u8> {
        if hex == "-" {
            return vec![];
        }
        hex.as_bytes()
            .chunks_exact(2)
            .map(|p| u8::from_str_radix(std::str::from_utf8(p).unwrap(), 16).unwrap())
            .collect()
    }
    fn dec_hex(result: Result<Vec<u8>, Base64Error>) -> String {
        result
            .map(|v| to_hex(&v))
            .unwrap_or_else(|_| "ERR".to_string())
    }

    #[test]
    fn matches_original_nginx_c() {
        let fixtures = include_str!("../tests/fixtures/string_base64.tsv");
        let mut count = 0;
        for (i, line) in fixtures.lines().enumerate() {
            let columns: Vec<_> = line.split('\t').collect();
            assert_eq!(columns.len(), 6, "fixture {i}");
            let data = from_hex(columns[0]);
            let results = [
                to_hex(&ngx_hex_dump(&data)),
                to_hex(&ngx_encode_base64(&data)),
                to_hex(&ngx_encode_base64url(&data)),
                dec_hex(ngx_decode_base64(&data)),
                dec_hex(ngx_decode_base64url(&data)),
            ];
            for (j, actual) in results.iter().enumerate() {
                assert_eq!(
                    actual.as_str(),
                    columns[j + 1],
                    "fixture {i}, function {j}: {}",
                    columns[0]
                );
            }
            count += 1;
        }
        assert!(count >= 6000, "insufficient C reference vectors");
    }

    #[test]
    fn nginx_padding_and_trailing_bytes() {
        assert_eq!(ngx_encode_base64(b"f"), b"Zg==".to_vec());
        assert_eq!(ngx_encode_base64url(b"f"), b"Zg".to_vec());
        assert_eq!(ngx_decode_base64(b"Zg==garbage"), Ok(b"f".to_vec()));
        assert_eq!(ngx_decode_base64(b"=anything"), Ok(vec![]));
        assert_eq!(ngx_decode_base64url(b"Zm8=trailing"), Ok(b"fo".to_vec()));
    }
}
