//! Differential port of `src/core/ngx_string.c::ngx_unescape_uri`.
//! `flags` follows NGINX's bitmask: `NGX_UNESCAPE_URI` = 1 and
//! `NGX_UNESCAPE_REDIRECT` = 2. Other bits are ignored by the C function.
//! In addition to output bytes, the caller-visible source and destination
//! pointer advancement is represented by `src_consumed` and `dst_written`.

pub const NGX_UNESCAPE_URI: usize = 1;
pub const NGX_UNESCAPE_REDIRECT: usize = 2;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnescapeUriResult {
    pub data: Vec<u8>,
    pub src_consumed: usize,
    pub dst_written: usize,
}

/// Preserve NGINX's URI unescape state machine on readable byte slices.
/// Allocation failure returns `None`; otherwise both the output and pointer
/// advances follow the original C implementation for valid buffers.
pub fn ngx_unescape_uri(input: &[u8], flags: usize) -> Option<UnescapeUriResult> {
    let mut out = Vec::new();
    out.try_reserve_exact(input.len()).ok()?;
    let mut i = 0usize;
    let mut state = 0u8;
    let mut decoded = 0u8;
    let mut first_hex = 0u8;

    while i < input.len() {
        let mut ch = input[i];
        i += 1;
        match state {
            0 => {
                if ch == b'?' && flags & (NGX_UNESCAPE_URI | NGX_UNESCAPE_REDIRECT) != 0 {
                    out.push(ch);
                    break;
                }
                if ch == b'%' {
                    state = 1;
                } else {
                    out.push(ch);
                }
            }
            1 => {
                if ch.is_ascii_digit() {
                    decoded = ch - b'0';
                    first_hex = ch;
                    state = 2;
                } else {
                    let c = ch | 0x20;
                    if (b'a'..=b'f').contains(&c) {
                        decoded = c - b'a' + 10;
                        first_hex = ch;
                        state = 2;
                    } else {
                        state = 0;
                        out.push(ch);
                    }
                }
            }
            2 => {
                state = 0;
                if ch.is_ascii_digit() {
                    ch = (decoded << 4) + (ch - b'0');
                    if flags & NGX_UNESCAPE_REDIRECT != 0 && !(ch > b'%' && ch < 0x7f) {
                        out.extend_from_slice(&[b'%', first_hex, input[i - 1]]);
                    } else {
                        out.push(ch);
                    }
                } else {
                    let c = ch | 0x20;
                    if (b'a'..=b'f').contains(&c) {
                        ch = (decoded << 4) + (c - b'a') + 10;
                        if flags & NGX_UNESCAPE_URI != 0 {
                            out.push(ch);
                            if ch == b'?' {
                                break;
                            }
                        } else if flags & NGX_UNESCAPE_REDIRECT != 0 {
                            if ch == b'?' {
                                out.push(ch);
                                break;
                            }
                            if ch > b'%' && ch < 0x7f {
                                out.push(ch);
                            } else {
                                out.extend_from_slice(&[b'%', first_hex, input[i - 1]]);
                            }
                        } else {
                            out.push(ch);
                        }
                    }
                }
            }
            _ => unreachable!("three-state NGINX URI decoder"),
        }
    }

    Some(UnescapeUriResult {
        dst_written: out.len(),
        data: out,
        src_consumed: i,
    })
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
        let fixture = include_str!("../tests/fixtures/unescape_uri.tsv");
        let mut count = 0;
        let mut modes = [0usize; 8];
        for (index, row) in fixture.lines().enumerate() {
            let fields: Vec<_> = row.split('\t').collect();
            assert_eq!(fields.len(), 5, "fixture {index}");
            let flags: usize = fields[0].parse().unwrap();
            assert!(flags < 8, "fixture {index}");
            let input = hexdecode(fields[1]);
            let consumed: usize = fields[2].parse().unwrap();
            let written: usize = fields[3].parse().unwrap();
            let output = hexdecode(fields[4]);
            let actual = ngx_unescape_uri(&input, flags).expect("allocation");
            assert_eq!(actual.data, output, "output fixture {index}");
            assert_eq!(
                actual.src_consumed, consumed,
                "src position fixture {index}"
            );
            assert_eq!(actual.dst_written, written, "dst position fixture {index}");
            assert_eq!(actual.data.len(), written, "length fixture {index}");
            modes[flags] += 1;
            count += 1;
        }
        assert_eq!(count, 16384);
        assert_eq!(modes, [2048; 8]);
    }

    #[test]
    fn malformed_percent_sequences_follow_nginx() {
        assert_eq!(ngx_unescape_uri(b"%", 0).unwrap().data, b"");
        assert_eq!(ngx_unescape_uri(b"%Z", 0).unwrap().data, b"Z");
        assert_eq!(ngx_unescape_uri(b"%2Z", 0).unwrap().data, b"");
        assert_eq!(ngx_unescape_uri(b"%2", 0).unwrap().src_consumed, 2);
    }

    #[test]
    fn query_terminator_stops_before_remaining_bytes() {
        let plain = ngx_unescape_uri(b"a?tail", NGX_UNESCAPE_URI).unwrap();
        assert_eq!(plain.data, b"a?");
        assert_eq!(plain.src_consumed, 2);
        let quoted = ngx_unescape_uri(b"%3Ftail", NGX_UNESCAPE_REDIRECT).unwrap();
        assert_eq!(quoted.data, b"?");
        assert_eq!(quoted.src_consumed, 3);
        assert_eq!(ngx_unescape_uri(b"a?tail", 0).unwrap().data, b"a?tail");
    }

    #[test]
    fn redirect_retains_disallowed_decoded_bytes() {
        assert_eq!(
            ngx_unescape_uri(b"%00%2F%FF", NGX_UNESCAPE_REDIRECT)
                .unwrap()
                .data,
            b"%00/%FF"
        );
        assert_eq!(
            ngx_unescape_uri(b"%00%2F%FF", NGX_UNESCAPE_URI)
                .unwrap()
                .data,
            b"\0/\xff"
        );
    }
}
