//! Port of NGINX `src/core/ngx_hash.c`: hash keys, `ngx_hash_init` and
//! `ngx_hash_find` (exact-match hash). Wildcard hashes and the key builder
//! (`ngx_hash_keys_array_init`, `ngx_hash_add_key`) are separate groups.
//!
//! `ngx_hash_init` builds the table in [`NgxPool`] memory exactly as C does:
//! the same bucket-count search, the same pool allocations (`ngx_pcalloc`
//! for the bucket array, with a 24-byte wildcard header when the caller has
//! no `ngx_hash_t`; `ngx_palloc(len + cacheline)` for the elements), the
//! element region aligned to the cache line by the real address, and the
//! same element encoding inside it:
//!
//! ```text
//! value: 8 bytes (the C `void *`; 0 is NULL and ends the bucket)
//! len:   2 bytes (u_short)
//! name:  len bytes, lowercased with ngx_strlow, padded to 8
//! ```
//!
//! Values are opaque `u64` (the C pointer), so a value of 0 ends its bucket
//! early and hides the names after it, as in C. Pinned target: Linux
//! x86_64, 8-byte pointers, `ngx_cacheline_size` 64.
//!
//! Divergence outside the C contract: `bucket_size` 8..=23 with no name
//! that has data makes C divide by zero (NRS-044); Rust returns
//! [`NgxHashError::DivisionByZero`].

use crate::ngx_palloc::NgxSmallPoolError;
use crate::ngx_palloc_large::{NgxPool, NgxPoolAllocation};

/// `ngx_cacheline_size` on the pinned target (`NGX_CPU_CACHE_LINE`).
pub const NGX_CACHELINE_SIZE: usize = 64;
const PTR: usize = 8;
/// `sizeof(ngx_hash_wildcard_t)`.
const WILDCARD_HEADER: usize = 24;

/// `ngx_hash(key, c)`: `key * 31 + c`, wrapping like `ngx_uint_t`.
pub fn ngx_hash(key: u64, c: u8) -> u64 {
    key.wrapping_mul(31).wrapping_add(u64::from(c))
}

/// `ngx_tolower`: ASCII `A`..`Z` only.
fn tolower(c: u8) -> u8 {
    if c.is_ascii_uppercase() { c | 0x20 } else { c }
}

/// `ngx_hash_key`.
pub fn ngx_hash_key(data: &[u8]) -> u64 {
    data.iter().fold(0, |key, &c| ngx_hash(key, c))
}

/// `ngx_hash_key_lc`.
pub fn ngx_hash_key_lc(data: &[u8]) -> u64 {
    data.iter().fold(0, |key, &c| ngx_hash(key, tolower(c)))
}

/// `ngx_hash_strlow(dst, src, n)` with `n = src.len()`; `dst` must hold at
/// least `src.len()` bytes. Returns the key of the lowercased bytes.
pub fn ngx_hash_strlow(dst: &mut [u8], src: &[u8]) -> u64 {
    let mut key = 0;
    for (d, &s) in dst[..src.len()].iter_mut().zip(src) {
        *d = tolower(s);
        key = ngx_hash(key, *d);
    }
    key
}

/// `ngx_hash_key_t`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NgxHashKey {
    /// `key.data`; `None` is NULL (the entry is skipped).
    pub key: Option<Vec<u8>>,
    pub key_hash: u64,
    /// The C `void *value`; 0 is NULL.
    pub value: u64,
}

/// The `ngx_hash_init_t` parameters that affect the build.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NgxHashInit {
    pub max_size: usize,
    pub bucket_size: usize,
    /// `hinit->hash == NULL`: allocate the `ngx_hash_t` inside a
    /// `ngx_hash_wildcard_t` together with the bucket array.
    pub wildcard_header: bool,
}

/// Messages `ngx_hash_init` logs, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NgxHashLog {
    /// EMERG "could not build %s, you should increase %s_max_size".
    MaxSize,
    /// EMERG "could not build %s, too large %s_bucket_size".
    BucketSizeTooLarge,
    /// EMERG "could not build %s, you should increase %s_bucket_size".
    BucketSize,
    /// WARN "could not build optimal %s ... ignoring %s_bucket_size".
    Optimal,
    /// EMERG from a failed native allocation (`malloc`/`posix_memalign`).
    Alloc,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NgxHashError {
    MaxSize,
    BucketSizeTooLarge,
    BucketSize,
    Pool(NgxSmallPoolError),
    /// C divides by zero here (NRS-044).
    DivisionByZero,
}

/// One element of a bucket walk: offset from the aligned region start,
/// stored length, value and stored (lowercased) name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NgxHashElt {
    pub offset: usize,
    pub len: u16,
    pub value: u64,
    pub name: Vec<u8>,
}

/// One bucket of a walk: its elements and the NULL terminator's offset.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NgxHashBucket {
    pub elts: Vec<NgxHashElt>,
    pub end: usize,
}

/// A built `ngx_hash_t`.
#[derive(Clone, Debug)]
pub struct NgxHash {
    pool_id: u64,
    size: usize,
    header: Option<NgxPoolAllocation>,
    buckets_allocation: Option<NgxPoolAllocation>,
    region: NgxPoolAllocation,
    base: usize,
    buckets: Vec<Option<usize>>,
}

fn align(n: usize, a: usize) -> usize {
    (n + (a - 1)) & !(a - 1)
}

/// `NGX_HASH_ELT_SIZE(name)`.
fn elt_size(len: usize) -> usize {
    PTR + align(len + 2, PTR)
}

/// `ngx_hash_init` on `pool`; returns the hash or the error, and the log
/// messages C emits along the way (also on success: `Optimal`).
pub fn ngx_hash_init(
    pool: &mut NgxPool,
    init: &NgxHashInit,
    names: &[NgxHashKey],
) -> (Result<NgxHash, NgxHashError>, Vec<NgxHashLog>) {
    let mut log = Vec::new();
    let result = build(pool, init, names, &mut log);
    (result, log)
}

fn build(
    pool: &mut NgxPool,
    init: &NgxHashInit,
    names: &[NgxHashKey],
    log: &mut Vec<NgxHashLog>,
) -> Result<NgxHash, NgxHashError> {
    let cacheline = NGX_CACHELINE_SIZE;

    if init.max_size == 0 {
        log.push(NgxHashLog::MaxSize);
        return Err(NgxHashError::MaxSize);
    }

    if init.bucket_size > 65536 - cacheline {
        log.push(NgxHashLog::BucketSizeTooLarge);
        return Err(NgxHashError::BucketSizeTooLarge);
    }

    for name in names {
        if let Some(key) = &name.key {
            if init.bucket_size < elt_size(key.len()) + PTR {
                log.push(NgxHashLog::BucketSize);
                return Err(NgxHashError::BucketSize);
            }
        }
    }

    // test = ngx_alloc(max_size * sizeof(u_short))
    let fail_alloc = |log: &mut Vec<NgxHashLog>, e| {
        log.push(NgxHashLog::Alloc);
        Err(NgxHashError::Pool(e))
    };
    if let Err(e) = pool.native_temporary_allocation() {
        return fail_alloc(log, e);
    }
    let mut test: Vec<u16> = Vec::new();
    if test.try_reserve_exact(init.max_size).is_err() {
        return fail_alloc(log, NgxSmallPoolError::OutOfMemory);
    }
    test.resize(init.max_size, 0);

    // bucket_size - sizeof(void *) wraps like ngx_uint_t
    let bucket_size = init.bucket_size.wrapping_sub(PTR);
    let per_bucket = bucket_size / (2 * PTR);
    if per_bucket == 0 {
        return Err(NgxHashError::DivisionByZero);
    }
    let nelts = names.len();
    let mut start = nelts / per_bucket;
    if start == 0 {
        start = 1;
    }
    if init.max_size > 10000 && nelts != 0 && init.max_size / nelts < 100 {
        start = init.max_size - 1000;
    }

    let mut found = None;
    'size: for size in start..=init.max_size {
        test[..size].fill(0);
        for name in names {
            let Some(key) = &name.key else { continue };
            let k = (name.key_hash % size as u64) as usize;
            let len = usize::from(test[k]) + elt_size(key.len());
            if len > bucket_size {
                continue 'size;
            }
            test[k] = len as u16;
        }
        found = Some(size);
        break;
    }

    let size = match found {
        Some(size) => size,
        None => {
            log.push(NgxHashLog::Optimal);
            init.max_size
        }
    };

    test[..size].fill(PTR as u16);

    for name in names {
        let Some(key) = &name.key else { continue };
        let k = (name.key_hash % size as u64) as usize;
        let len = usize::from(test[k]) + elt_size(key.len());
        if len > 65536 - cacheline {
            log.push(NgxHashLog::MaxSize);
            return Err(NgxHashError::MaxSize);
        }
        test[k] = len as u16;
    }

    let mut len = 0;
    for t in &mut test[..size] {
        if usize::from(*t) == PTR {
            continue;
        }
        *t = align(usize::from(*t), cacheline) as u16;
        len += usize::from(*t);
    }

    let (header, buckets_allocation) = if init.wildcard_header {
        match pool.pcalloc(WILDCARD_HEADER + size * PTR) {
            Ok(a) => (Some(a), None),
            Err(e) => return fail_alloc(log, e),
        }
    } else {
        match pool.pcalloc(size * PTR) {
            Ok(a) => (None, Some(a)),
            Err(e) => return fail_alloc(log, e),
        }
    };

    let region = match pool.palloc(len + cacheline) {
        Ok(a) => a,
        Err(e) => return fail_alloc(log, e),
    };

    // elts = ngx_align_ptr(elts, ngx_cacheline_size): by the real address
    let address = pool.bytes(region).expect("fresh region").as_ptr() as usize;
    let base = align(address, cacheline) - address;

    let mut buckets = vec![None; size];
    let mut offset = 0;
    for (i, t) in test[..size].iter().enumerate() {
        if usize::from(*t) == PTR {
            continue;
        }
        buckets[i] = Some(offset);
        offset += usize::from(*t);
    }

    test[..size].fill(0);

    let bytes = pool.bytes_mut(region).expect("fresh region");
    let elements = &mut bytes[base..];

    for name in names {
        let Some(key) = &name.key else { continue };
        let k = (name.key_hash % size as u64) as usize;
        let at = buckets[k].expect("bucket of a live name") + usize::from(test[k]);
        elements[at..at + PTR].copy_from_slice(&name.value.to_le_bytes());
        elements[at + PTR..at + PTR + 2].copy_from_slice(&(key.len() as u16).to_le_bytes());
        for (d, &s) in elements[at + PTR + 2..at + PTR + 2 + key.len()]
            .iter_mut()
            .zip(key)
        {
            *d = tolower(s);
        }
        test[k] += elt_size(key.len()) as u16;
    }

    for (i, bucket) in buckets.iter().enumerate() {
        if let Some(b) = bucket {
            let at = b + usize::from(test[i]);
            elements[at..at + PTR].fill(0);
        }
    }

    Ok(NgxHash {
        pool_id: pool.pool_id(),
        size,
        header,
        buckets_allocation,
        region,
        base,
        buckets,
    })
}

impl NgxHash {
    /// `hash->size`.
    pub fn size(&self) -> usize {
        self.size
    }
    /// The `ngx_hash_wildcard_t` allocation holding `ngx_hash_t` and the
    /// bucket array (`hinit->hash == NULL`).
    pub fn header(&self) -> Option<NgxPoolAllocation> {
        self.header
    }
    /// The separate bucket array (caller-owned `ngx_hash_t`).
    pub fn buckets_allocation(&self) -> Option<NgxPoolAllocation> {
        self.buckets_allocation
    }
    /// The `ngx_palloc(len + cacheline)` element region.
    pub fn region(&self) -> NgxPoolAllocation {
        self.region
    }
    /// Bucket start offsets from the aligned region start; `None` is NULL.
    pub fn buckets(&self) -> &[Option<usize>] {
        &self.buckets
    }

    fn elements<'a>(&self, pool: &'a NgxPool) -> Option<&'a [u8]> {
        if pool.pool_id() != self.pool_id {
            return None;
        }
        pool.bytes(self.region)?.get(self.base..)
    }

    fn read(elements: &[u8], at: usize) -> (u64, usize) {
        let value = u64::from_le_bytes(elements[at..at + PTR].try_into().unwrap());
        let len = u16::from_le_bytes(elements[at + PTR..at + PTR + 2].try_into().unwrap());
        (value, usize::from(len))
    }

    /// `ngx_hash_find(hash, key, name, len)`: the value (non-zero) or
    /// `None` for NULL. Names are compared byte for byte.
    pub fn find(&self, pool: &NgxPool, key: u64, name: &[u8]) -> Option<u64> {
        let elements = self.elements(pool)?;
        let mut at = self.buckets[(key % self.size as u64) as usize]?;

        loop {
            let (value, len) = Self::read(elements, at);
            if value == 0 {
                return None;
            }
            if len == name.len() && &elements[at + PTR + 2..at + PTR + 2 + len] == name {
                return Some(value);
            }
            at = align(at + PTR + 2 + len, PTR);
        }
    }

    /// The elements of each bucket up to its NULL terminator, and the
    /// terminator's offset; `None` for a NULL bucket.
    pub fn walk(&self, pool: &NgxPool) -> Option<Vec<Option<NgxHashBucket>>> {
        let elements = self.elements(pool)?;
        Some(
            self.buckets
                .iter()
                .map(|bucket| {
                    let mut at = (*bucket)?;
                    let mut elts = Vec::new();
                    loop {
                        let (value, len) = Self::read(elements, at);
                        if value == 0 {
                            return Some(NgxHashBucket { elts, end: at });
                        }
                        elts.push(NgxHashElt {
                            offset: at,
                            len: len as u16,
                            value,
                            name: elements[at + PTR + 2..at + PTR + 2 + len].to_vec(),
                        });
                        at = align(at + PTR + 2 + len, PTR);
                    }
                })
                .collect(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ngx_palloc::NgxAllocFaultPlan;

    fn unhex(s: &str) -> Vec<u8> {
        if s == "-" {
            return Vec::new();
        }
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
            .collect()
    }

    fn hex(b: &[u8]) -> String {
        use std::fmt::Write;
        if b.is_empty() {
            return "-".to_string();
        }
        b.iter().fold(String::new(), |mut s, x| {
            write!(s, "{x:02x}").unwrap();
            s
        })
    }

    #[test]
    fn keys_match_8192_original_c_vectors() {
        let fixture = include_str!("../tests/fixtures/hash_key.tsv");
        let mut rows = 0;
        for (case, line) in fixture.lines().enumerate() {
            let c: Vec<&str> = line.split('\t').collect();
            assert_eq!(c.len(), 5, "fields {case}");
            let input = unhex(c[0]);
            assert_eq!(ngx_hash_key(&input).to_string(), c[1], "key {case}");
            assert_eq!(ngx_hash_key_lc(&input).to_string(), c[2], "key_lc {case}");
            let mut low = vec![0; input.len()];
            assert_eq!(
                ngx_hash_strlow(&mut low, &input).to_string(),
                c[3],
                "strlow {case}"
            );
            assert_eq!(hex(&low), c[4], "strlow bytes {case}");
            rows += 1;
        }
        assert_eq!(rows, 8192);
    }

    fn render(a: NgxPoolAllocation) -> String {
        match a {
            NgxPoolAllocation::Small(v) => format!("S{}:{}", v.block(), v.offset()),
            NgxPoolAllocation::Large { slot, .. } => format!("L{slot}"),
        }
    }

    fn region(a: NgxPoolAllocation) -> String {
        match a {
            NgxPoolAllocation::Small(v) => format!("S{}", v.block()),
            NgxPoolAllocation::Large { slot, .. } => format!("L{slot}"),
        }
    }

    fn log_tag(l: &NgxHashLog) -> &'static str {
        match l {
            NgxHashLog::MaxSize => "max",
            NgxHashLog::BucketSizeTooLarge => "bucket_large",
            NgxHashLog::BucketSize => "bucket",
            NgxHashLog::Optimal => "optimal",
            NgxHashLog::Alloc => "alloc",
        }
    }

    #[test]
    fn init_and_find_match_4096_original_c_builds_with_injected_failures() {
        let fixture = include_str!("../tests/fixtures/hash.tsv");
        let (mut rows, mut built) = (0, 0);

        for (case, line) in fixture.lines().enumerate() {
            let c: Vec<&str> = line.split('\t').collect();
            assert_eq!(c.len(), 20, "fields {case}");
            let plan = if c[1] == "-" {
                NgxAllocFaultPlan::none()
            } else {
                NgxAllocFaultPlan::failing(c[1].split(';').map(|v| v.parse::<u64>().unwrap()))
            };

            let mut pool = match NgxPool::with_fault_plan(c[0].parse().unwrap(), plan) {
                Ok(pool) => pool,
                Err(NgxSmallPoolError::OutOfMemory) => {
                    assert_eq!(c[7], "NULL", "create {case}");
                    assert_eq!(c[9], "alloc", "create log {case}");
                    assert_eq!(c[19], "1", "calls {case}");
                    rows += 1;
                    continue;
                }
                Err(e) => panic!("unexpected {e:?} {case}"),
            };
            assert_eq!(c[7], "OK", "create {case}");

            let names: Vec<NgxHashKey> = if c[5] == "-" {
                Vec::new()
            } else {
                c[5].split(';')
                    .map(|item| {
                        let p: Vec<&str> = item.split(':').collect();
                        NgxHashKey {
                            key_hash: p[0].parse().unwrap(),
                            key: if p[1] == "N" { None } else { Some(unhex(p[1])) },
                            value: p[2].parse().unwrap(),
                        }
                    })
                    .collect()
            };
            let init = NgxHashInit {
                max_size: c[2].parse().unwrap(),
                bucket_size: c[3].parse().unwrap(),
                wildcard_header: c[4] == "1",
            };

            let (result, log) = ngx_hash_init(&mut pool, &init, &names);
            let log: Vec<&str> = log.iter().map(log_tag).collect();
            assert_eq!(
                if log.is_empty() {
                    "-".to_string()
                } else {
                    log.join(",")
                },
                c[9],
                "log {case}"
            );

            match result {
                Err(e) => {
                    assert_eq!(c[8], "ERR", "init {case} ({e:?})");
                    assert!(c[10..14].iter().all(|&f| f == "-"), "columns {case}");
                }
                Ok(hash) => {
                    built += 1;
                    assert_eq!(c[8], "OK", "init {case}");
                    assert_eq!(hash.size().to_string(), c[10], "size {case}");

                    let header = hash.header().map_or_else(|| "-".to_string(), render);
                    let buckets = hash
                        .buckets_allocation()
                        .map_or_else(|| "+24".to_string(), render);
                    let reg = if hash.buckets().iter().any(Option::is_some) {
                        region(hash.region())
                    } else {
                        "-".to_string()
                    };
                    assert_eq!(format!("{header}|{buckets}|{reg}"), c[11], "allocs {case}");

                    let walk: Vec<String> = hash
                        .walk(&pool)
                        .unwrap()
                        .into_iter()
                        .map(|b| match b {
                            None => "-".to_string(),
                            Some(NgxHashBucket { elts, end }) => {
                                use std::fmt::Write;
                                let mut s = elts.iter().fold(String::new(), |mut s, e| {
                                    write!(
                                        s,
                                        "{}:{}:{}:{}+",
                                        e.offset,
                                        e.len,
                                        e.value,
                                        hex(&e.name)
                                    )
                                    .unwrap();
                                    s
                                });
                                write!(s, "T{end}").unwrap();
                                s
                            }
                        })
                        .collect();
                    assert_eq!(walk.join(";"), c[12], "buckets {case}");

                    let lookups: Vec<String> = if c[6] == "-" {
                        Vec::new()
                    } else {
                        c[6].split(';')
                            .map(|q| {
                                let (k, h) = q.split_once(':').unwrap();
                                hash.find(&pool, k.parse().unwrap(), &unhex(h))
                                    .unwrap_or(0)
                                    .to_string()
                            })
                            .collect()
                    };
                    assert_eq!(
                        if lookups.is_empty() {
                            "-".to_string()
                        } else {
                            lookups.join(",")
                        },
                        c[13],
                        "lookups {case}"
                    );
                }
            }

            let states: Vec<String> = pool
                .block_states()
                .map(|(last, failed)| format!("{last}:{failed}"))
                .collect();
            let large: String = pool
                .large_states()
                .map(|l| if l { '1' } else { '0' })
                .collect();
            assert_eq!(pool.max_small().to_string(), c[14], "max {case}");
            assert_eq!(pool.block_count().to_string(), c[15], "blocks {case}");
            assert_eq!(pool.current_block().to_string(), c[16], "current {case}");
            assert_eq!(states.join(","), c[17], "states {case}");
            assert_eq!(
                if large.is_empty() { "-" } else { &large },
                c[18],
                "large {case}"
            );
            assert_eq!(
                pool.native_allocation_calls().to_string(),
                c[19],
                "calls {case}"
            );
            rows += 1;
        }

        assert_eq!(rows, 4096);
        assert!(built > 1500, "fixture must build tables");
    }

    #[test]
    fn null_value_ends_its_bucket() {
        let mut pool = NgxPool::new(4096).unwrap();
        let names = [
            NgxHashKey {
                key: Some(b"a".to_vec()),
                key_hash: 0,
                value: 0,
            },
            NgxHashKey {
                key: Some(b"b".to_vec()),
                key_hash: 0,
                value: 7,
            },
        ];
        let init = NgxHashInit {
            max_size: 1,
            bucket_size: 128,
            wildcard_header: true,
        };
        let (hash, log) = ngx_hash_init(&mut pool, &init, &names);
        let hash = hash.unwrap();
        assert!(log.is_empty());
        assert_eq!(hash.find(&pool, 0, b"b"), None);
    }

    #[test]
    fn names_are_stored_lowercase_and_compared_exactly() {
        let mut pool = NgxPool::new(4096).unwrap();
        let names = [NgxHashKey {
            key: Some(b"Host".to_vec()),
            key_hash: 5,
            value: 9,
        }];
        let init = NgxHashInit {
            max_size: 8,
            bucket_size: 64,
            wildcard_header: false,
        };
        let hash = ngx_hash_init(&mut pool, &init, &names).0.unwrap();
        assert_eq!(hash.find(&pool, 5, b"host"), Some(9));
        assert_eq!(hash.find(&pool, 5, b"Host"), None);
    }

    #[test]
    fn small_bucket_without_live_names_is_refused_where_c_divides_by_zero() {
        let mut pool = NgxPool::new(1024).unwrap();
        let init = NgxHashInit {
            max_size: 4,
            bucket_size: 16,
            wildcard_header: false,
        };
        let (r, _) = ngx_hash_init(&mut pool, &init, &[]);
        assert_eq!(r.unwrap_err(), NgxHashError::DivisionByZero);
    }
}
