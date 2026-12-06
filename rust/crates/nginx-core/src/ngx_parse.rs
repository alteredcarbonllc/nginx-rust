//! Port of `src/core/ngx_parse.c`: size, offset and interval parsing.
//! A `Result` replaces the C `NGX_ERROR` sentinel; numeric success values
//! and invalid-input behavior are validated against the C implementation.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ParseError;

fn decimal(data: &[u8], max: i64) -> Result<i64, ParseError> {
    if data.is_empty() {
        return Err(ParseError);
    }
    data.iter().try_fold(0_i64, |value, &b| {
        if !b.is_ascii_digit() {
            return Err(ParseError);
        }
        value
            .checked_mul(10)
            .and_then(|v| v.checked_add(i64::from(b - b'0')))
            .filter(|&v| v <= max)
            .ok_or(ParseError)
    })
}

fn parse_with_suffix(data: &[u8], offset: bool) -> Result<i64, ParseError> {
    let (&last, _) = data.split_last().ok_or(ParseError)?;
    let scale: i64 = match last {
        b'K' | b'k' => 1024,
        b'M' | b'm' => 1024 * 1024,
        b'G' | b'g' if offset => 1024 * 1024 * 1024,
        _ => 1,
    };
    let digits = if scale == 1 {
        data
    } else {
        &data[..data.len() - 1]
    };
    let max = if offset { i64::MAX } else { isize::MAX as i64 };
    decimal(digits, max / scale)?
        .checked_mul(scale)
        .ok_or(ParseError)
}

pub fn ngx_parse_size(data: &[u8]) -> Result<isize, ParseError> {
    parse_with_suffix(data, false).map(|v| v as isize)
}

pub fn ngx_parse_offset(data: &[u8]) -> Result<i64, ParseError> {
    parse_with_suffix(data, true)
}

/// Parse a duration as seconds (`is_sec = true`) or milliseconds.
/// Like the original NGINX routine, months have 30 days and years 365 days.
pub fn ngx_parse_time(data: &[u8], is_sec: bool) -> Result<isize, ParseError> {
    const YEAR: i64 = 60 * 60 * 24 * 365;
    const MONTH: i64 = 60 * 60 * 24 * 30;
    const WEEK: i64 = 60 * 60 * 24 * 7;
    const DAY: i64 = 60 * 60 * 24;
    const HOUR: i64 = 60 * 60;
    const MINUTE: i64 = 60;

    let mut valid = false;
    let mut value = 0_i64;
    let mut total = 0_i64;
    let max_int = isize::MAX as i64;
    // 0=start, 1=year, 2=month, ..., 7=sec, 8=msec, 9=space.
    let mut step: u8 = if is_sec { 0 } else { 2 };
    let mut p = 0;

    while p < data.len() {
        let b = data[p];
        if b.is_ascii_digit() {
            value = value
                .checked_mul(10)
                .and_then(|v| v.checked_add(i64::from(b - b'0')))
                .filter(|&v| v <= max_int)
                .ok_or(ParseError)?;
            valid = true;
            p += 1;
            continue;
        }
        p += 1;

        let (next_step, mut scale) = match b {
            b'y' if step <= 0 => (1, YEAR),
            b'M' if step < 2 => (2, MONTH),
            b'w' if step < 3 => (3, WEEK),
            b'd' if step < 4 => (4, DAY),
            b'h' if step < 5 => (5, HOUR),
            b'm' if p < data.len() && data[p] == b's' => {
                if is_sec || step >= 8 {
                    return Err(ParseError);
                }
                p += 1;
                (8, 1)
            }
            b'm' if step < 6 => (6, MINUTE),
            b's' if step < 7 => (7, 1),
            b' ' if step < 7 => (9, 1),
            _ => return Err(ParseError),
        };
        step = next_step;
        let mut max_value = max_int / scale;
        if step != 8 && !is_sec {
            scale *= 1000;
            max_value /= 1000;
        }
        if value > max_value {
            return Err(ParseError);
        }
        let scaled = value.checked_mul(scale).ok_or(ParseError)?;
        total = total
            .checked_add(scaled)
            .filter(|&v| v <= max_int)
            .ok_or(ParseError)?;
        value = 0;
        while p < data.len() && data[p] == b' ' {
            p += 1;
        }
    }

    if !valid {
        return Err(ParseError);
    }
    if !is_sec {
        value = value.checked_mul(1000).ok_or(ParseError)?;
    }
    let result = total
        .checked_add(value)
        .filter(|&v| v <= max_int)
        .ok_or(ParseError)?;
    Ok(result as isize)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_nginx_c_vectors() {
        let fixtures = include_str!("../tests/fixtures/parse.tsv");
        let mut count = 0;
        for (index, line) in fixtures.lines().enumerate() {
            let fields: Vec<_> = line.split('\t').collect();
            assert_eq!(fields.len(), 5, "fixture {index}");
            let hex = fields[0];
            assert_eq!(hex.len() % 2, 0);
            let data: Vec<u8> = (0..hex.len())
                .step_by(2)
                .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
                .collect();
            let actual = [
                ngx_parse_size(&data).map(|v| v as i64).unwrap_or(-1),
                ngx_parse_offset(&data).unwrap_or(-1),
                ngx_parse_time(&data, true).map(|v| v as i64).unwrap_or(-1),
                ngx_parse_time(&data, false).map(|v| v as i64).unwrap_or(-1),
            ];
            for (j, value) in actual.iter().enumerate() {
                let expected: i64 = fields[j + 1].parse().unwrap();
                assert_eq!(*value, expected, "fixture {index}, parser {j}, input {hex}");
            }
            count += 1;
        }
        assert!(count >= 3600, "insufficient C reference vectors");
    }
}
