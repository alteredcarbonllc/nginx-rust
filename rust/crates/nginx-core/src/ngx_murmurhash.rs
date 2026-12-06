//! Port of src/core/ngx_murmurhash.c.
//! MurmurHash2, seed 0, matching NGINX semantics.

const M: u32 = 0x5bd1_e995;

pub fn ngx_murmur_hash2(data: &[u8]) -> u32 {
    let mut h = data.len() as u32;
    let mut chunks = data.chunks_exact(4);

    for chunk in &mut chunks {
        let mut k = u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);

        k = k.wrapping_mul(M);
        k ^= k >> 24;
        k = k.wrapping_mul(M);

        h = h.wrapping_mul(M) ^ k;
    }

    let rest = chunks.remainder();

    if rest.len() >= 3 {
        h ^= (rest[2] as u32) << 16;
    }
    if rest.len() >= 2 {
        h ^= (rest[1] as u32) << 8;
    }
    if let Some(&byte) = rest.first() {
        h ^= byte as u32;
        h = h.wrapping_mul(M);
    }

    h ^= h >> 13;
    h = h.wrapping_mul(M);
    h ^= h >> 15;

    h
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_nginx_c_vectors() {
        let fixtures = include_str!("../tests/fixtures/murmurhash2.tsv");

        for (index, line) in fixtures.lines().enumerate() {
            let (hex, expected_hex) = line.split_once('\t').unwrap();

            let input: Vec<u8> = (0..hex.len())
                .step_by(2)
                .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
                .collect();

            let expected = u32::from_str_radix(expected_hex, 16).unwrap();

            assert_eq!(ngx_murmur_hash2(&input), expected, "NGINX C vector {index}");
        }
    }
}
