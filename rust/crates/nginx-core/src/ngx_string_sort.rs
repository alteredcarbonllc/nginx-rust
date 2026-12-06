//! Stable insertion-sort port of `ngx_sort()` in `src/core/ngx_string.c`.
//! Byte records are stored in one slice; `element_size` is the C record size.
//! C compares `cmp(previous, pending) > 0` and shifts only strictly greater
//! records, keeping their relative order when keys compare equal.
//!
//! On valid input, comparison sequence and sorted bytes are checked against
//! the *unmodified* NGINX C function on Linux x86_64.

use std::cmp::Ordering;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NgxSortError {
    ZeroElementSize,
    IncompleteRecord,
    AllocationFailed,
}

/// Sort fixed-size byte records in place, preserving the order of equal keys.
/// The comparator sees raw record bytes, like C's `(const void *, const void *)`.
/// Invalid layouts are rejected rather than performing invalid pointer arithmetic.
/// Returns `AllocationFailed` if the temporary record buffer cannot be reserved.
pub fn ngx_sort<F>(data: &mut [u8], element_size: usize, mut compare: F) -> Result<(), NgxSortError>
where
    F: FnMut(&[u8], &[u8]) -> Ordering,
{
    if element_size == 0 {
        return Err(NgxSortError::ZeroElementSize);
    }
    if data.len() % element_size != 0 {
        return Err(NgxSortError::IncompleteRecord);
    }

    let mut pending = Vec::<u8>::new();
    pending
        .try_reserve_exact(element_size)
        .map_err(|_| NgxSortError::AllocationFailed)?;
    pending.resize(element_size, 0);

    for item in 1..(data.len() / element_size) {
        let start = item * element_size;
        pending.copy_from_slice(&data[start..start + element_size]);
        let mut pos = start;
        while pos >= element_size {
            let prev = pos - element_size;
            if compare(&data[prev..pos], &pending) != Ordering::Greater {
                break;
            }
            data.copy_within(prev..pos, pos);
            pos = prev;
        }
        data[pos..pos + element_size].copy_from_slice(&pending);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    fn decode(value: &str) -> Vec<u8> {
        if value == "-" {
            return vec![];
        }
        value
            .as_bytes()
            .chunks_exact(2)
            .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
            .collect()
    }

    fn cmp(mode: usize, left: &[u8], right: &[u8]) -> Ordering {
        match mode {
            0 => left[0].cmp(&right[0]),
            1 => right[0].cmp(&left[0]),
            2 => (left[0] & 15).cmp(&(right[0] & 15)),
            3 => (left[0] & 3).cmp(&(right[0] & 3)),
            4 => left[left.len() - 1].cmp(&right[right.len() - 1]),
            5 => {
                let first = left[0].cmp(&right[0]);
                if first == Ordering::Equal && left.len() > 1 {
                    left[1].cmp(&right[1])
                } else {
                    first
                }
            }
            6 => (left[0] as i8).cmp(&(right[0] as i8)),
            _ => unreachable!("invalid comparator mode"),
        }
    }

    #[test]
    fn matches_unmodified_original_nginx_c() {
        let fixtures = include_str!("../tests/fixtures/string_sort.tsv");
        assert_eq!(fixtures.lines().count(), 8192);
        for (index, row) in fixtures.lines().enumerate() {
            let f: Vec<&str> = row.split('\t').collect();
            assert_eq!(f.len(), 6, "C fixture {index}");
            let size: usize = f[0].parse().unwrap();
            let n: usize = f[1].parse().unwrap();
            let mode: usize = f[2].parse().unwrap();
            let mut data = decode(f[3]);
            let expected = decode(f[4]);
            let calls_expected: usize = f[5].parse().unwrap();
            assert_eq!(data.len(), n * size, "input length {index}");
            let calls = Cell::new(0usize);
            ngx_sort(&mut data, size, |a, b| {
                calls.set(calls.get() + 1);
                cmp(mode, a, b)
            })
            .unwrap();
            assert_eq!(data, expected, "sorted bytes fixture {index}");
            assert_eq!(
                calls.get(),
                calls_expected,
                "comparator order fixture {index}"
            );
        }
    }

    #[test]
    fn preserves_order_of_equal_keys() {
        let mut records = *b"b0a0b1a1b2a2";
        ngx_sort(&mut records, 2, |a, b| a[0].cmp(&b[0])).unwrap();
        assert_eq!(&records, b"a0a1a2b0b1b2");
    }

    #[test]
    fn rejects_invalid_layout_without_mutation() {
        let mut input = *b"abc";
        assert_eq!(
            ngx_sort(&mut input, 0, |_, _| Ordering::Equal),
            Err(NgxSortError::ZeroElementSize)
        );
        assert_eq!(
            ngx_sort(&mut input, 2, |_, _| Ordering::Equal),
            Err(NgxSortError::IncompleteRecord)
        );
        assert_eq!(&input, b"abc");
    }
}
