//! Numeric subset of original `src/core/ngx_string.c` (six functions).
//! Validated against the original NGINX C implementation on Linux x86_64.
//! These parsers deliberately accept bytes rather than UTF-8 strings.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NumericParseError;

fn decimal(data: &[u8], max: i64) -> Result<i64, NumericParseError> {
    if data.is_empty() {
        return Err(NumericParseError);
    }
    let cutoff = max / 10;
    let cutlim = max % 10;
    let mut value = 0_i64;
    for &b in data {
        if !b.is_ascii_digit() {
            return Err(NumericParseError);
        }
        let digit = i64::from(b - b'0');
        if value > cutoff || (value == cutoff && digit > cutlim) {
            return Err(NumericParseError);
        }
        value = value * 10 + digit;
    }
    Ok(value)
}

pub fn ngx_atoi(data: &[u8]) -> Result<isize, NumericParseError> {
    decimal(data, isize::MAX as i64).map(|v| v as isize)
}

pub fn ngx_atosz(data: &[u8]) -> Result<isize, NumericParseError> {
    decimal(data, isize::MAX as i64).map(|v| v as isize)
}

pub fn ngx_atoof(data: &[u8]) -> Result<i64, NumericParseError> {
    decimal(data, i64::MAX)
}

pub fn ngx_atotm(data: &[u8]) -> Result<i64, NumericParseError> {
    decimal(data, i64::MAX)
}

/// Fixed-point decimal, keeping the NGINX `point` convention.
/// For example, `ngx_atofp(b"10.5", 2) == Ok(1050)`.
pub fn ngx_atofp(data: &[u8], mut point: usize) -> Result<isize, NumericParseError> {
    if data.is_empty() {
        return Err(NumericParseError);
    }
    let mut value = 0_i64;
    let mut dot = false;
    let max = isize::MAX as i64;
    let cutoff = max / 10;
    let cutlim = max % 10;
    for &b in data {
        if point == 0 {
            return Err(NumericParseError);
        }
        if b == b'.' {
            if dot {
                return Err(NumericParseError);
            }
            dot = true;
            continue;
        }
        if !b.is_ascii_digit() {
            return Err(NumericParseError);
        }
        let digit = i64::from(b - b'0');
        if value > cutoff || (value == cutoff && digit > cutlim) {
            return Err(NumericParseError);
        }
        value = value * 10 + digit;
        if dot {
            point -= 1;
        }
    }
    for _ in 0..point {
        if value > cutoff {
            return Err(NumericParseError);
        }
        value *= 10;
    }
    Ok(value as isize)
}

pub fn ngx_hextoi(data: &[u8]) -> Result<isize, NumericParseError> {
    if data.is_empty() {
        return Err(NumericParseError);
    }
    let mut value = 0_i64;
    let cutoff = (isize::MAX as i64) / 16;
    for &b in data {
        if value > cutoff {
            return Err(NumericParseError);
        }
        let digit = match b {
            b'0'..=b'9' => i64::from(b - b'0'),
            b'a'..=b'f' => i64::from(b - b'a' + 10),
            b'A'..=b'F' => i64::from(b - b'A' + 10),
            _ => return Err(NumericParseError),
        };
        value = value * 16 + digit;
    }
    Ok(value as isize)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_nginx_c_vectors() {
        let fixtures = include_str!("../tests/fixtures/string_numeric.tsv");
        let mut count = 0;
        for (index, line) in fixtures.lines().enumerate() {
            let columns: Vec<&str> = line.split('\t').collect();
            assert_eq!(columns.len(), 8, "fixture {index}");
            let point: usize = columns[0].parse().unwrap();
            let hex = columns[1];
            assert_eq!(hex.len() % 2, 0);
            let data: Vec<u8> = (0..hex.len())
                .step_by(2)
                .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
                .collect();
            let actual = [
                ngx_atoi(&data).map(|v| v as i64).unwrap_or(-1),
                ngx_atofp(&data, point).map(|v| v as i64).unwrap_or(-1),
                ngx_atosz(&data).map(|v| v as i64).unwrap_or(-1),
                ngx_atoof(&data).unwrap_or(-1),
                ngx_atotm(&data).unwrap_or(-1),
                ngx_hextoi(&data).map(|v| v as i64).unwrap_or(-1),
            ];
            for (j, got) in actual.iter().enumerate() {
                let expected: i64 = columns[j + 2].parse().unwrap();
                assert_eq!(
                    *got, expected,
                    "fixture {index}, function {j}, input {hex}, point {point}"
                );
            }
            count += 1;
        }
        assert!(count >= 5000, "insufficient C reference fixtures");
    }
}
