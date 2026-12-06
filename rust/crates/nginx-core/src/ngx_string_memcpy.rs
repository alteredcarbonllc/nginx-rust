//! Conditional `ngx_memcpy` port of `src/core/ngx_string.c` and `ngx_string.h`.
//!
//! At `NGX_MEMCPY_LIMIT == 0`, NGINX uses a void-valued macro wrapping C
//! `memcpy`; at nonzero limits it compiles a function returning `dst`, logging
//! an alert and invoking `ngx_debug_point()` before the copy if `n > limit`.
//! The callback in this Rust adapter models those two ordered events, assuming
//! the debug hook returns normally. Actual NGINX debug-point handling may stop
//! execution and must be integrated separately.
//!
//! Safe Rust slices prohibit overlapping mutable/immutable regions and allow
//! bounds checks before any copy; this rejects invalid C caller contracts.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NgxMemcpyError {
    DestinationTooShort,
    SourceTooShort,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NgxMemcpyEvent {
    Alert { bytes: usize },
    DebugPoint,
}

/// Copy exactly `n` bytes and leave all other destination bytes unchanged.
/// `None` models the macro branch (`NGX_MEMCPY_LIMIT == 0`). `Some(limit)`
/// models the compiled function branch for a nonzero configuration limit.
///
/// Returns the destination slice's initial address (as a Rust borrow); unlike
/// the C macro branch this typed API has a useful return value in both modes.
/// The diagnostic hook must return normally to reach the copy.
/// Invalid lengths are rejected before invoking callbacks or changing bytes.
pub fn ngx_memcpy<'a, F>(
    destination: &'a mut [u8],
    source: &[u8],
    n: usize,
    limit: Option<usize>,
    mut on_event: F,
) -> Result<&'a mut [u8], NgxMemcpyError>
where
    F: FnMut(NgxMemcpyEvent),
{
    if n > destination.len() {
        return Err(NgxMemcpyError::DestinationTooShort);
    }
    if n > source.len() {
        return Err(NgxMemcpyError::SourceTooShort);
    }
    if let Some(limit) = limit {
        if n > limit {
            on_event(NgxMemcpyEvent::Alert { bytes: n });
            on_event(NgxMemcpyEvent::DebugPoint);
        }
    }
    destination[..n].copy_from_slice(&source[..n]);
    Ok(destination)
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
            .map(|pair| u8::from_str_radix(core::str::from_utf8(pair).unwrap(), 16).unwrap())
            .collect()
    }

    #[test]
    fn matches_unmodified_original_nginx_c_both_compile_modes() {
        let rows = include_str!("../tests/fixtures/string_memcpy.tsv");
        assert_eq!(rows.lines().count(), 8192);
        for (index, row) in rows.lines().enumerate() {
            let f: Vec<_> = row.split('\t').collect();
            assert_eq!(f.len(), 9, "fixture {index}");
            let limit: usize = f[0].parse().unwrap();
            let n: usize = f[1].parse().unwrap();
            let offset: usize = f[2].parse().unwrap();
            let src = decode(f[3]);
            let mut dest = decode(f[4]);
            let expected = decode(f[5]);
            let expected_trace = f[6];
            let logged_size: usize = f[7].parse().unwrap();
            let expected_ptr: i32 = f[8].parse().unwrap();
            assert_eq!(src.len(), n, "source length {index}");
            assert_eq!(dest.len(), 160, "destination length {index}");
            assert!(n <= 160 - offset, "layout {index}");
            let pointer = dest[offset..].as_ptr();
            let mut events = Vec::new();
            let returned = ngx_memcpy(
                &mut dest[offset..],
                &src,
                n,
                if limit == 0 { None } else { Some(limit) },
                |event| events.push(event),
            )
            .unwrap();
            assert_eq!(returned.as_ptr(), pointer, "destination ptr {index}");
            if limit == 0 {
                assert_eq!(expected_ptr, -1, "C macro has no return value {index}");
            } else {
                assert_eq!(expected_ptr, 1, "C function ptr {index}");
            }
            assert_eq!(dest, expected, "copied bytes {index}");
            let trace: String = events
                .iter()
                .map(|event| match event {
                    NgxMemcpyEvent::Alert { .. } => 'L',
                    NgxMemcpyEvent::DebugPoint => 'D',
                })
                .collect();
            assert_eq!(if trace.is_empty() { "-" } else { &trace }, expected_trace);
            let captured_bytes = events.iter().find_map(|event| match event {
                NgxMemcpyEvent::Alert { bytes } => Some(*bytes),
                _ => None,
            });
            assert_eq!(
                captured_bytes.unwrap_or(0),
                logged_size,
                "logged bytes {index}"
            );
        }
    }

    #[test]
    fn rejects_short_slices_without_copy_or_diagnostic() {
        let mut dest = [0xa5, 0x5a];
        let mut events = Vec::new();
        assert_eq!(
            ngx_memcpy(&mut dest[..1], &[1, 2], 2, Some(1), |e| events.push(e)),
            Err(NgxMemcpyError::DestinationTooShort)
        );
        assert_eq!(
            ngx_memcpy(&mut dest[..], &[1], 2, Some(1), |e| events.push(e)),
            Err(NgxMemcpyError::SourceTooShort)
        );
        assert!(events.is_empty());
        assert_eq!(dest, [0xa5, 0x5a]);
    }

    #[test]
    fn exact_threshold_and_zero_length_do_not_emit_events() {
        let mut dest = [0x55u8; 4];
        let mut events = Vec::new();
        ngx_memcpy(&mut dest, &[9, 8], 2, Some(2), |e| events.push(e)).unwrap();
        assert_eq!(dest, [9, 8, 0x55, 0x55]);
        ngx_memcpy(&mut dest, &[], 0, None, |e| events.push(e)).unwrap();
        assert!(events.is_empty());
    }
}
