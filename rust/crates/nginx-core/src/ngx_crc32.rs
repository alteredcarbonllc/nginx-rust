//! Port of `src/core/ngx_crc32.c` and `src/core/ngx_crc32.h`.
//! Table generation is compile-time; runtime CRC algorithms match NGINX.
//! No C FFI or runtime allocation is required.

const CRC32_POLY: u32 = 0xedb8_8320;
const CRC32C_POLY: u32 = 0x82f6_3b78;

const fn make_table<const N: usize>(poly: u32, bits: usize) -> [u32; N] {
    let mut table = [0u32; N];
    let mut i = 0;
    while i < N {
        let mut crc = i as u32;
        let mut j = 0;
        while j < bits {
            crc = if crc & 1 == 0 {
                crc >> 1
            } else {
                (crc >> 1) ^ poly
            };
            j += 1;
        }
        table[i] = crc;
        i += 1;
    }
    table
}

const CRC32_TABLE16: [u32; 16] = make_table(CRC32_POLY, 4);
const CRC32_TABLE256: [u32; 256] = make_table(CRC32_POLY, 8);
const CRC32C_TABLE256: [u32; 256] = make_table(CRC32C_POLY, 8);

/// Exact short-table nibble algorithm from NGINX.
pub fn ngx_crc32_short(data: &[u8]) -> u32 {
    let mut crc = u32::MAX;
    for &byte in data {
        crc = CRC32_TABLE16[((crc ^ u32::from(byte & 0x0f)) & 0x0f) as usize] ^ (crc >> 4);
        crc = CRC32_TABLE16[((crc ^ u32::from(byte >> 4)) & 0x0f) as usize] ^ (crc >> 4);
    }
    !crc
}

/// Standard CRC32, matching `ngx_crc32_long`.
pub fn ngx_crc32_long(data: &[u8]) -> u32 {
    let mut crc = ngx_crc32_init();
    ngx_crc32_update(&mut crc, data);
    ngx_crc32_final(&mut crc);
    crc
}

/// Standard CRC32C (Castagnoli), matching `ngx_crc32c_long`.
pub fn ngx_crc32c_long(data: &[u8]) -> u32 {
    let mut crc = ngx_crc32c_init();
    ngx_crc32c_update(&mut crc, data);
    ngx_crc32c_final(&mut crc);
    crc
}

/// Start an incremental CRC32 computation.
pub const fn ngx_crc32_init() -> u32 {
    u32::MAX
}

/// Update an incremental CRC32 computation; finalize only when finished.
pub fn ngx_crc32_update(crc: &mut u32, data: &[u8]) {
    for &byte in data {
        *crc = CRC32_TABLE256[(((*crc) ^ u32::from(byte)) & 0xff) as usize] ^ (*crc >> 8);
    }
}

pub fn ngx_crc32_final(crc: &mut u32) {
    *crc ^= u32::MAX;
}

/// Start an incremental CRC32C computation.
pub const fn ngx_crc32c_init() -> u32 {
    u32::MAX
}

pub fn ngx_crc32c_update(crc: &mut u32, data: &[u8]) {
    for &byte in data {
        *crc = CRC32C_TABLE256[(((*crc) ^ u32::from(byte)) & 0xff) as usize] ^ (*crc >> 8);
    }
}

pub fn ngx_crc32c_final(crc: &mut u32) {
    *crc ^= u32::MAX;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_nginx_c_vectors() {
        let fixtures = include_str!("../tests/fixtures/crc32.tsv");
        assert_eq!(fixtures.lines().count(), 556);

        for (index, line) in fixtures.lines().enumerate() {
            let fields: Vec<&str> = line.split('\t').collect();
            assert_eq!(fields.len(), 6, "invalid C fixture {index}");
            let hex = fields[0];
            assert_eq!(hex.len() % 2, 0, "invalid hex at {index}");
            let bytes: Vec<u8> = hex
                .as_bytes()
                .chunks_exact(2)
                .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
                .collect();
            let expected: Vec<u32> = fields[1..]
                .iter()
                .map(|v| u32::from_str_radix(v, 16).unwrap())
                .collect();

            assert_eq!(ngx_crc32_short(&bytes), expected[0], "short {index}");
            assert_eq!(ngx_crc32_long(&bytes), expected[1], "long {index}");
            assert_eq!(ngx_crc32c_long(&bytes), expected[2], "crc32c {index}");

            let a = bytes.len() / 3;
            let b = bytes.len().saturating_sub(1).max(a);
            let mut crc32 = ngx_crc32_init();
            let mut crc32c = ngx_crc32c_init();
            for part in [&bytes[..a], &bytes[a..b], &bytes[b..]] {
                ngx_crc32_update(&mut crc32, part);
                ngx_crc32c_update(&mut crc32c, part);
            }
            ngx_crc32_final(&mut crc32);
            ngx_crc32c_final(&mut crc32c);
            assert_eq!(crc32, expected[3], "CRC32 incremental {index}");
            assert_eq!(crc32c, expected[4], "CRC32C incremental {index}");
            assert_eq!(expected[0], expected[1], "C short vs long {index}");
            assert_eq!(expected[1], expected[3], "C CRC32 vs incremental {index}");
            assert_eq!(expected[2], expected[4], "C CRC32C vs incremental {index}");
        }
    }
}
