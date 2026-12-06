//! Port of `src/core/ngx_parse_time.c::ngx_parse_http_time`.
//! Mirrors NGINX's historic HTTP-date grammar and 64-bit Linux time_t semantics.
//! Returns -1 for NGX_ERROR, as the C function does (also a possible timestamp).

const NGX_ERROR: i64 = -1;

#[inline]
fn byte(input: &[u8], offset: usize) -> u8 {
    input.get(offset).copied().unwrap_or(0)
}

#[inline]
fn digit(value: u8) -> Option<u64> {
    value
        .is_ascii_digit()
        .then_some(u64::from(value.wrapping_sub(b'0')))
}

fn digits(input: &[u8], offset: usize, count: usize) -> Option<u64> {
    let mut result = 0;
    for i in 0..count {
        result = result * 10 + digit(byte(input, offset + i))?;
    }
    Some(result)
}

fn parse_http_time(input: &[u8]) -> Option<i64> {
    // 0 = undetected, 1 = RFC 822/1123, 2 = RFC 850, 3 = asctime.
    let mut fmt = 0_u8;
    let mut p = 0_usize;
    while p < input.len() {
        if byte(input, p) == b',' {
            break;
        }
        if byte(input, p) == b' ' {
            fmt = 3;
            break;
        }
        p += 1;
    }
    p += 1;
    while p < input.len() && byte(input, p) == b' ' {
        p += 1;
    }
    if input.len().saturating_sub(p) < 18 {
        return None;
    }

    let mut day = 0_u64;
    if fmt != 3 {
        day = digits(input, p, 2)?;
        p += 2;
        fmt = match byte(input, p) {
            b' ' => 1,
            b'-' => 2,
            _ => return None,
        };
        if fmt == 1 && input.len().saturating_sub(p) < 18 {
            return None;
        }
        p += 1;
    }

    // Deliberately preserve the original NGINX month-dispatch shortcuts.
    let mut month: i64 = match byte(input, p) {
        b'J' => {
            if byte(input, p + 1) == b'a' {
                0
            } else if byte(input, p + 2) == b'n' {
                5
            } else {
                6
            }
        }
        b'F' => 1,
        b'M' => {
            if byte(input, p + 2) == b'r' {
                2
            } else {
                4
            }
        }
        b'A' => {
            if byte(input, p + 1) == b'p' {
                3
            } else {
                7
            }
        }
        b'S' => 8,
        b'O' => 9,
        b'N' => 10,
        b'D' => 11,
        _ => return None,
    };
    p += 3;
    if (fmt == 1 && byte(input, p) != b' ') || (fmt == 2 && byte(input, p) != b'-') {
        return None;
    }
    p += 1;

    let mut year = 0_u64;
    if fmt == 1 {
        year = digits(input, p, 4)?;
        p += 4;
    } else if fmt == 2 {
        year = digits(input, p, 2)?;
        year += if year < 70 { 2000 } else { 1900 };
        p += 2;
    }

    if fmt == 3 {
        if byte(input, p) == b' ' {
            p += 1;
        }
        day = digit(byte(input, p))?;
        p += 1;
        if byte(input, p) != b' ' {
            day = day * 10 + digit(byte(input, p))?;
            p += 1;
        }
        if input.len().saturating_sub(p) < 14 {
            return None;
        }
    }

    if byte(input, p) != b' ' {
        return None;
    }
    p += 1;
    let hour = digits(input, p, 2)?;
    p += 2;
    if byte(input, p) != b':' {
        return None;
    }
    p += 1;
    let minute = digits(input, p, 2)?;
    p += 2;
    if byte(input, p) != b':' {
        return None;
    }
    p += 1;
    let second = digits(input, p, 2)?;
    if fmt == 3 {
        p += 2;
        if byte(input, p) != b' ' {
            return None;
        }
        p += 1;
        year = digits(input, p, 4)?;
    }

    if hour > 23 || minute > 59 || second > 59 {
        return None;
    }
    const MDAY: [u64; 12] = [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    if day == 29 && month == 1 {
        if (year & 3) != 0 || (year % 100 == 0 && year % 400 != 0) {
            return None;
        }
    } else if day > MDAY[month as usize] {
        return None;
    }

    month -= 1;
    if month <= 0 {
        month += 12;
        year = year.wrapping_sub(1);
    }
    // Match unsigned ngx_uint_t/uint64_t arithmetic from Linux x86_64 C.
    let days = 365_u64
        .wrapping_mul(year)
        .wrapping_add(year / 4)
        .wrapping_sub(year / 100)
        .wrapping_add(year / 400)
        .wrapping_add(367 * month as u64 / 12)
        .wrapping_sub(30)
        .wrapping_add(day)
        .wrapping_sub(1)
        .wrapping_sub(719_527)
        .wrapping_add(31 + 28);
    let seconds = days
        .wrapping_mul(86_400)
        .wrapping_add(hour * 3_600 + minute * 60 + second);
    Some(seconds as i64)
}

/// Parse an HTTP date with the exact NGINX `time_t` return convention.
pub fn ngx_parse_http_time(input: &[u8]) -> i64 {
    parse_http_time(input).unwrap_or(NGX_ERROR)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_nginx_c_vectors() {
        let fixtures = include_str!("../tests/fixtures/http_time.tsv");
        let mut count = 0;
        for (index, line) in fixtures.lines().enumerate() {
            let (hex, expected) = line.split_once('\t').expect("fixture must be TSV");
            assert_eq!(hex.len() % 2, 0);
            let input: Vec<u8> = (0..hex.len())
                .step_by(2)
                .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
                .collect();
            let expected: i64 = expected.parse().unwrap();
            assert_eq!(ngx_parse_http_time(&input), expected, "C vector {index}");
            count += 1;
        }
        assert!(count >= 2_500);
    }

    #[test]
    fn known_http_date() {
        assert_eq!(
            ngx_parse_http_time(b"Sun, 06 Nov 1994 08:49:37 GMT"),
            784_111_777
        );
    }
}
