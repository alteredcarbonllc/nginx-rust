//! Differential port of NGINX `ngx_escape_html` and `ngx_escape_json`.
//! NGINX escapes raw bytes, not Unicode scalar values. Both originals return
//! the *extra* byte count when dst == NULL and an end pointer otherwise.

const HEX: &[u8; 16] = b"0123456789ABCDEF";

#[inline]
fn html_entity(byte: u8) -> Option<&'static [u8]> {
    match byte {
        b'<' => Some(b"&lt;"),
        b'>' => Some(b"&gt;"),
        b'&' => Some(b"&amp;"),
        b'"' => Some(b"&quot;"),
        _ => None,
    }
}

/// Extra bytes needed beyond input length, like `ngx_escape_html(NULL, ...)`.
pub fn ngx_escape_html_extra(input: &[u8]) -> Option<usize> {
    input.iter().try_fold(0usize, |sum, &byte| {
        let extra = html_entity(byte).map_or(0, |v| v.len() - 1);
        sum.checked_add(extra)
    })
}

/// Escape bytes with precisely NGINX's four HTML entities.
pub fn ngx_escape_html(input: &[u8]) -> Option<Vec<u8>> {
    let capacity = input.len().checked_add(ngx_escape_html_extra(input)?)?;
    let mut out = Vec::new();
    out.try_reserve_exact(capacity).ok()?;
    for &byte in input {
        match html_entity(byte) {
            Some(entity) => out.extend_from_slice(entity),
            None => out.push(byte),
        }
    }
    Some(out)
}

/// Extra bytes needed beyond input length, like `ngx_escape_json(NULL, ...)`.
pub fn ngx_escape_json_extra(input: &[u8]) -> Option<usize> {
    input.iter().try_fold(0usize, |sum, &byte| {
        let extra = match byte {
            b'\\' | b'"' | b'\n' | b'\r' | b'\t' | b'\x08' | b'\x0c' => 1,
            0..=0x1f => 5,
            _ => 0,
        };
        sum.checked_add(extra)
    })
}

/// NGINX's raw-byte JSON escaping; no UTF-8 validation is performed.
pub fn ngx_escape_json(input: &[u8]) -> Option<Vec<u8>> {
    let capacity = input.len().checked_add(ngx_escape_json_extra(input)?)?;
    let mut out = Vec::new();
    out.try_reserve_exact(capacity).ok()?;
    for &byte in input {
        match byte {
            b'\\' => out.extend_from_slice(b"\\\\"),
            b'"' => out.extend_from_slice(b"\\\""),
            b'\n' => out.extend_from_slice(b"\\n"),
            b'\r' => out.extend_from_slice(b"\\r"),
            b'\t' => out.extend_from_slice(b"\\t"),
            b'\x08' => out.extend_from_slice(b"\\b"),
            b'\x0c' => out.extend_from_slice(b"\\f"),
            0..=0x1f => {
                out.extend_from_slice(b"\\u00");
                out.push(HEX[(byte >> 4) as usize]);
                out.push(HEX[(byte & 0x0f) as usize]);
            }
            _ => out.push(byte),
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hexdecode(hex: &str) -> Vec<u8> {
        if hex == "-" {
            return Vec::new();
        }
        hex.as_bytes()
            .chunks_exact(2)
            .map(|p| u8::from_str_radix(std::str::from_utf8(p).unwrap(), 16).unwrap())
            .collect()
    }

    #[test]
    fn matches_original_nginx_c() {
        let fixture = include_str!("../tests/fixtures/escape_html_json.tsv");
        let mut count = 0;
        for (i, row) in fixture.lines().enumerate() {
            let cells: Vec<_> = row.split('\t').collect();
            assert_eq!(cells.len(), 5, "fixture {i}");
            let input = hexdecode(cells[0]);
            let html_extra: usize = cells[1].parse().unwrap();
            let html_output = hexdecode(cells[2]);
            let json_extra: usize = cells[3].parse().unwrap();
            let json_output = hexdecode(cells[4]);
            assert_eq!(
                ngx_escape_html_extra(&input),
                Some(html_extra),
                "html count {i}"
            );
            assert_eq!(ngx_escape_html(&input), Some(html_output), "html bytes {i}");
            assert_eq!(
                ngx_escape_json_extra(&input),
                Some(json_extra),
                "json count {i}"
            );
            assert_eq!(ngx_escape_json(&input), Some(json_output), "json bytes {i}");
            count += 1;
        }
        assert_eq!(count, 8192);
    }

    #[test]
    fn preserves_nginx_html_scope() {
        assert_eq!(
            ngx_escape_html(b"'<>&\""),
            Some(b"'&lt;&gt;&amp;&quot;".to_vec())
        );
    }

    #[test]
    fn preserves_non_utf8_raw_bytes() {
        assert_eq!(ngx_escape_json(b"\xff\x80"), Some(b"\xff\x80".to_vec()));
        assert_eq!(ngx_escape_json(b"\x1f"), Some(b"\\u001F".to_vec()));
    }
}
