//! Byte-oriented, bounded port of `ngx_sprintf`, `ngx_snprintf`,
//! `ngx_slprintf` and `ngx_vslprintf` from `src/core/ngx_string.c`.
//! C varargs are replaced by checked typed arguments; no FFI is needed.
//! The current differential matrix is Linux x86_64, 64-bit size/time types.

use crate::ngx_string_format_helpers::{ngx_sprintf_num, ngx_sprintf_str};

#[derive(Clone, Copy, Debug)]
pub enum NgxFormatArg<'a> {
    Signed(i64),
    Unsigned(u64),
    Float(f64),
    Bytes(&'a [u8]),
    Variable(&'a [u8]),
    Pointer(usize),
    Char(u8),
}

fn argument<'a, 'b>(
    args: &'b [NgxFormatArg<'a>],
    index: &mut usize,
) -> Option<&'b NgxFormatArg<'a>> {
    let value = args.get(*index)?;
    *index += 1;
    // The returned borrow is tied to args, not to the contents of a format string.
    Some(value)
}

fn put(buf: &mut [u8], pos: &mut usize, value: u8) -> Option<()> {
    if *pos >= buf.len() {
        return None;
    }
    buf[*pos] = value;
    *pos += 1;
    Some(())
}

/// Returns the number of written bytes (end-pointer offset).
/// A short destination returns a truncated result, like NGINX.
/// Malformed format/argument combinations return None without raw memory reads.
pub fn ngx_vslprintf(buf: &mut [u8], fmt: &[u8], args: &[NgxFormatArg<'_>]) -> Option<usize> {
    let mut pos = 0usize;
    let mut fi = 0usize;
    let mut ai = 0usize;
    while fi < fmt.len() && fmt[fi] != 0 && pos < buf.len() {
        if fmt[fi] != b'%' {
            put(buf, &mut pos, fmt[fi])?;
            fi += 1;
            continue;
        }
        fi += 1;
        let zero = if fmt.get(fi) == Some(&b'0') {
            b'0'
        } else {
            b' '
        };
        let mut width = 0usize;
        let mut signed = true;
        let mut hex = 0usize;
        let mut max_width = false;
        let mut frac_width = 0usize;
        let mut string_len = None;
        while fmt.get(fi).is_some_and(|b| b.is_ascii_digit()) {
            width = width
                .checked_mul(10)?
                .checked_add(usize::from(fmt[fi] - b'0'))?;
            fi += 1;
        }
        loop {
            match fmt.get(fi).copied()? {
                b'u' => {
                    signed = false;
                    fi += 1;
                }
                b'm' => {
                    max_width = true;
                    fi += 1;
                }
                b'X' => {
                    hex = 2;
                    signed = false;
                    fi += 1;
                }
                b'x' => {
                    hex = 1;
                    signed = false;
                    fi += 1;
                }
                b'.' => {
                    fi += 1;
                    while fmt.get(fi).is_some_and(|b| b.is_ascii_digit()) {
                        frac_width = frac_width
                            .checked_mul(10)?
                            .checked_add(usize::from(fmt[fi] - b'0'))?;
                        fi += 1;
                    }
                    break;
                }
                b'*' => {
                    string_len = match argument(args, &mut ai)? {
                        NgxFormatArg::Unsigned(n) => Some(usize::try_from(*n).ok()?),
                        _ => return None,
                    };
                    fi += 1;
                }
                _ => break,
            }
        }
        let format = fmt.get(fi).copied()?;
        match format {
            b'V' | b'v' | b's' => {
                let data = match (format, argument(args, &mut ai)?) {
                    (b'V' | b'v', NgxFormatArg::Variable(bytes)) => *bytes,
                    (b's', NgxFormatArg::Bytes(bytes)) => *bytes,
                    _ => return None,
                };
                let length = if format == b's' {
                    string_len
                } else {
                    Some(data.len())
                };
                pos += ngx_sprintf_str(&mut buf[pos..], data, length, hex)?;
                fi += 1;
                continue;
            }
            b'c' => {
                let b = match argument(args, &mut ai)? {
                    NgxFormatArg::Char(value) => *value,
                    _ => return None,
                };
                put(buf, &mut pos, b)?;
                fi += 1;
                continue;
            }
            b'Z' | b'N' | b'%' => {
                put(
                    buf,
                    &mut pos,
                    match format {
                        b'Z' => 0,
                        b'N' => b'\n',
                        _ => b'%',
                    },
                )?;
                fi += 1;
                continue;
            }
            b'f' => {
                let mut f = match argument(args, &mut ai)? {
                    NgxFormatArg::Float(value) => *value,
                    _ => return None,
                };
                // C's float-to-integer cast requires a finite in-range value.
                if !f.is_finite() || f.abs() >= i64::MAX as f64 {
                    return None;
                }
                if f < 0.0 {
                    put(buf, &mut pos, b'-')?;
                    f = -f;
                }
                let mut whole = f as u64;
                let mut frac = 0u64;
                if frac_width > 0 {
                    let mut scale = 1u64;
                    for _ in 0..frac_width {
                        scale = scale.checked_mul(10)?;
                    }
                    frac = ((f - whole as f64) * scale as f64 + 0.5) as u64;
                    if frac == scale {
                        whole += 1;
                        frac = 0;
                    }
                }
                pos += ngx_sprintf_num(&mut buf[pos..], whole, zero, 0, width);
                if frac_width > 0 {
                    if pos < buf.len() {
                        put(buf, &mut pos, b'.')?;
                    }
                    pos += ngx_sprintf_num(&mut buf[pos..], frac, b'0', 0, frac_width);
                }
                fi += 1;
                continue;
            }
            _ => {}
        }
        let mut integer_signed = 0i64;
        let mut integer_unsigned = 0u64;
        match format {
            b'O' | b'P' | b'T' | b'r' => {
                integer_signed = match argument(args, &mut ai)? {
                    NgxFormatArg::Signed(v) => *v,
                    _ => return None,
                };
                signed = true;
            }
            b'M' => {
                let value = match argument(args, &mut ai)? {
                    NgxFormatArg::Unsigned(v) => *v,
                    _ => return None,
                };
                if value == u64::MAX {
                    signed = true;
                    integer_signed = -1;
                } else {
                    signed = false;
                    integer_unsigned = value;
                }
            }
            b'z' | b'i' | b'd' | b'l' | b'D' | b'L' | b'A' => {
                if signed {
                    integer_signed = match argument(args, &mut ai)? {
                        NgxFormatArg::Signed(v) => *v,
                        _ => return None,
                    };
                } else {
                    integer_unsigned = match argument(args, &mut ai)? {
                        NgxFormatArg::Unsigned(v) => *v,
                        _ => return None,
                    };
                }
                if max_width && (format == b'i' || format == b'A') {
                    width = 20;
                }
            }
            b'p' => {
                integer_unsigned = match argument(args, &mut ai)? {
                    NgxFormatArg::Pointer(v) => *v as u64,
                    _ => return None,
                };
                hex = 2;
                width = 2 * std::mem::size_of::<usize>();
                // C prints pointers with leading zeros.
                pos += ngx_sprintf_num(&mut buf[pos..], integer_unsigned, b'0', hex, width);
                fi += 1;
                continue;
            }
            // Mirrors C's unknown-specifier output (without consuming args).
            _ => {
                put(buf, &mut pos, format)?;
                fi += 1;
                continue;
            }
        }
        if signed {
            if integer_signed < 0 {
                put(buf, &mut pos, b'-')?;
                integer_unsigned = integer_signed.unsigned_abs();
            } else {
                integer_unsigned = integer_signed as u64;
            }
        }
        pos += ngx_sprintf_num(&mut buf[pos..], integer_unsigned, zero, hex, width);
        fi += 1;
    }
    Some(pos)
}

/// Rust's destination is always bounded, including this C-unbounded variant.
pub fn ngx_sprintf(buf: &mut [u8], fmt: &[u8], args: &[NgxFormatArg<'_>]) -> Option<usize> {
    ngx_vslprintf(buf, fmt, args)
}

pub fn ngx_snprintf(
    buf: &mut [u8],
    max: usize,
    fmt: &[u8],
    args: &[NgxFormatArg<'_>],
) -> Option<usize> {
    ngx_vslprintf(buf.get_mut(..max)?, fmt, args)
}

pub fn ngx_slprintf(
    buf: &mut [u8],
    last: usize,
    fmt: &[u8],
    args: &[NgxFormatArg<'_>],
) -> Option<usize> {
    ngx_vslprintf(buf.get_mut(..last)?, fmt, args)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn decode(h: &str) -> Vec<u8> {
        if h == "-" {
            return Vec::new();
        }
        h.as_bytes()
            .chunks_exact(2)
            .map(|b| u8::from_str_radix(std::str::from_utf8(b).unwrap(), 16).unwrap())
            .collect()
    }
    const FLOATS: [f64; 14] = [
        0.0, 1.0, 1.5, 2.125, 1.234375, 99.5, 15.0, -0.0, -1.25, -2.0, -0.125, 42.375, 0.999,
        99.999,
    ];
    fn scenario<'a>(
        kind: usize,
        a: u64,
        b: i64,
        f: f64,
        data: &'a [u8],
        n: usize,
    ) -> (&'static [u8], Vec<NgxFormatArg<'a>>) {
        use NgxFormatArg::{
            Bytes as B, Char as C, Float as F, Pointer as P, Signed as S, Unsigned as U,
            Variable as V,
        };
        let ca = (a & 255) as u8;
        match kind {
            0 => (b"%d", vec![S(b as i32 as i64)]),
            1 => (b"%ud", vec![U(a as u32 as u64)]),
            2 => (b"%05d", vec![S(b as i32 as i64)]),
            3 => (b"%8i", vec![S(b)]),
            4 => (b"%mi", vec![S(b)]),
            5 => (b"%mA", vec![S(b)]),
            6 => (b"%xD", vec![U(a as u32 as u64)]),
            7 => (b"%XL", vec![U(a)]),
            8 => (b"%uXL", vec![U(a)]),
            9 => (b"%O", vec![S(b)]),
            10 => (b"%P", vec![S(b as i32 as i64)]),
            11 => (b"%T", vec![S(b)]),
            12 => (b"%M", vec![U(a)]),
            13 => (b"%uz", vec![U(a)]),
            14 => (b"%z", vec![S(b)]),
            15 => (b"%r", vec![S(b)]),
            16 => (b"%p", vec![P(a as usize)]),
            17 => (b"%f", vec![F(f)]),
            18 => (b"%0.3f", vec![F(f)]),
            19 => (b"%12.5f", vec![F(f)]),
            20 => (b"%s", vec![B(data)]),
            21 => (b"%Xs", vec![B(data)]),
            22 => (b"%*s", vec![U(n as u64), B(data)]),
            23 => (b"%*Xs", vec![U(n as u64), B(data)]),
            24 => (b"%V", vec![V(data)]),
            25 => (b"%Xv", vec![V(data)]),
            26 => (b"%c", vec![C(ca)]),
            27 => (b"%Z", vec![]),
            28 => (b"%N", vec![]),
            29 => (b"%%%%", vec![]),
            30 => (b"pre=%d;hex=%XL", vec![S(b as i32 as i64), U(a)]),
            31 => (b"a:%V b:%uD", vec![V(data), U(a as u32 as u64)]),
            32 => (b"h:%*xs t:%c", vec![U(n as u64), B(data), C(ca)]),
            33 => (b"%umA", vec![U(a)]),
            34 => (b"%03uL", vec![U(a)]),
            35 => (b"%0mA", vec![S(b)]),
            36 => (b"%7.2f", vec![F(f)]),
            37 => (b"%d-%d", vec![S(b as i32 as i64), S(a as i32 as i64)]),
            38 => (b"%v", vec![V(data)]),
            39 => (b"abc", vec![]),
            _ => unreachable!(),
        }
    }
    #[test]
    fn matches_original_nginx_c_four_entrypoints() {
        let f = include_str!("../tests/fixtures/string_formatter.tsv");
        assert_eq!(f.lines().count(), 8192);
        for (i, line) in f.lines().enumerate() {
            let c: Vec<_> = line.split('\t').collect();
            assert_eq!(c.len(), 15, "fixture {i}");
            let kind: usize = c[0].parse().unwrap();
            let cap: usize = c[1].parse().unwrap();
            let a: u64 = c[2].parse().unwrap();
            let b: i64 = c[3].parse().unwrap();
            let fi: usize = c[4].parse().unwrap();
            let data = decode(c[5]);
            let n: usize = c[6].parse().unwrap();
            let (fmt, args) = scenario(kind, a, b, FLOATS[fi], &data, n);
            for (j, expected_col) in [7, 9, 11, 13].iter().enumerate() {
                let expected = decode(c[*expected_col]);
                let off: usize = c[*expected_col + 1].parse().unwrap();
                let mut dst = vec![0xa5; 1024];
                let pos = match j {
                    0 => ngx_sprintf(&mut dst[..1023], fmt, &args),
                    1 => ngx_snprintf(&mut dst, cap, fmt, &args),
                    2 => ngx_slprintf(&mut dst, cap, fmt, &args),
                    _ => ngx_vslprintf(&mut dst[..cap], fmt, &args),
                }
                .expect("valid typed arguments");
                assert_eq!(pos, off, "fixture {i}, entrypoint {j}: position");
                assert_eq!(
                    &dst[..pos],
                    expected.as_slice(),
                    "fixture {i}, entrypoint {j}: bytes"
                );
                assert!(
                    dst[pos..].iter().all(|&b| b == 0xa5),
                    "fixture {i}, entrypoint {j}: guard"
                );
            }
        }
    }
    #[test]
    fn rejects_invalid_args_and_overlong_destination() {
        assert_eq!(ngx_snprintf(&mut [0; 2], 3, b"abc", &[]), None);
        assert_eq!(ngx_vslprintf(&mut [0; 8], b"%d", &[]), None);
        assert_eq!(
            ngx_vslprintf(&mut [0; 8], b"%d", &[NgxFormatArg::Bytes(b"x")]),
            None
        );
    }
    #[test]
    fn nul_and_percent_behaviors() {
        let mut dst = [0xa5; 10];
        let out = ngx_sprintf(&mut dst, b"%Z%%%N", &[]).unwrap();
        assert_eq!(&dst[..out], b"\0%\n");
    }
}
