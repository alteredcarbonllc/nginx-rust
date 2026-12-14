//! Port of NGINX `src/core/ngx_hash.c`: hash keys, `ngx_hash_init` and
//! `ngx_hash_find` (exact-match hash), and wildcard hashes
//! (`ngx_hash_wildcard_init`, `ngx_hash_find_wc_head`,
//! `ngx_hash_find_wc_tail`, `ngx_hash_find_combined`). The key builder
//! (`ngx_hash_keys_array_init`, `ngx_hash_add_key`) is a separate group.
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

use crate::ngx_array::{NgxArray, NgxArrayError};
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
    /// A wildcard name without data (C dereferences NULL).
    NullWildcardName,
    /// A wildcard data value whose two low bits are set: C would read them
    /// as tag bits. Values must be pointer-aligned (multiples of 4).
    MisalignedValue,
    /// Two identical dot-free wildcard names in one group: C computes a
    /// length of `SIZE_MAX` for the nested name (NRS-045).
    DuplicateWildcardName,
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

/// `sizeof(ngx_hash_key_t)`: the element size of the temporary arrays.
const HASH_KEY_SIZE: usize = 32;

/// One `ngx_hash_wildcard_t`: an exact hash of labels and its own value.
#[derive(Clone, Debug)]
pub struct NgxWildcardNode {
    pub hash: NgxHash,
    /// `hwc->value`; 0 is NULL.
    pub value: u64,
}

/// A wildcard hash built by `ngx_hash_wildcard_init`: the top-level
/// `ngx_hash_wildcard_t` and the nested ones it points to.
///
/// In C an element value whose bit 1 is set is a pointer to a nested
/// `ngx_hash_wildcard_t` with two tag bits; here it is
/// `(node index << 2) | tag`, with the same tag meanings:
/// `00` data for "example.com" and "*.example.com", `01` data for
/// "*.example.com" only, `10` nested hash allowing both, `11` nested hash
/// allowing "*.example.com" only.
#[derive(Clone, Debug)]
pub struct NgxWildcardHash {
    nodes: Vec<NgxWildcardNode>,
    root: usize,
}

/// The pool for `hinit->temp_pool`: the main pool itself or another one.
pub enum NgxTempPool<'a> {
    Same,
    Other(&'a mut NgxPool),
}

fn temp<'a>(pool: &'a mut NgxPool, temp_pool: &'a mut NgxTempPool<'_>) -> &'a mut NgxPool {
    match temp_pool {
        NgxTempPool::Same => pool,
        NgxTempPool::Other(t) => t,
    }
}

/// `ngx_hash_wildcard_init`: `names` are already converted and sorted as
/// `ngx_hash_add_key` and the caller leave them; `key` is `hinit->key`.
/// The top-level hash is allocated with a wildcard header, as callers set
/// `hinit->hash = NULL`.
pub fn ngx_hash_wildcard_init(
    pool: &mut NgxPool,
    mut temp_pool: NgxTempPool<'_>,
    max_size: usize,
    bucket_size: usize,
    key: fn(&[u8]) -> u64,
    names: &[NgxHashKey],
) -> (Result<NgxWildcardHash, NgxHashError>, Vec<NgxHashLog>) {
    let mut log = Vec::new();
    let mut entries = Vec::with_capacity(names.len());

    for name in names {
        let Some(bytes) = name.key.as_deref() else {
            return (Err(NgxHashError::NullWildcardName), log);
        };
        if name.value & 3 != 0 {
            return (Err(NgxHashError::MisalignedValue), log);
        }
        entries.push((bytes, name.value));
    }

    let mut nodes = Vec::new();
    let init = NgxHashInit {
        max_size,
        bucket_size,
        wildcard_header: true,
    };
    let result = wildcard_level(
        pool,
        &mut temp_pool,
        &init,
        key,
        &entries,
        &mut nodes,
        &mut log,
    )
    .map(|root| NgxWildcardHash { nodes, root });
    (result, log)
}

fn array_error(log: &mut Vec<NgxHashLog>, e: NgxArrayError) -> NgxHashError {
    match e {
        NgxArrayError::Pool(p) => {
            log.push(NgxHashLog::Alloc);
            NgxHashError::Pool(p)
        }
        _ => NgxHashError::Pool(NgxSmallPoolError::OutOfMemory),
    }
}

fn wildcard_level(
    pool: &mut NgxPool,
    temp_pool: &mut NgxTempPool<'_>,
    init: &NgxHashInit,
    key: fn(&[u8]) -> u64,
    names: &[(&[u8], u64)],
    nodes: &mut Vec<NgxWildcardNode>,
    log: &mut Vec<NgxHashLog>,
) -> Result<usize, NgxHashError> {
    let nelts = names.len();

    // curr_names and next_names: ngx_array_init on the temp pool with
    // nelts slots each; pushes never exceed nelts, so they never grow.
    NgxArray::init(temp(pool, temp_pool), nelts, HASH_KEY_SIZE).map_err(|e| array_error(log, e))?;
    NgxArray::init(temp(pool, temp_pool), nelts, HASH_KEY_SIZE).map_err(|e| array_error(log, e))?;

    let mut curr: Vec<NgxHashKey> = Vec::new();
    let mut n = 0;

    while n < nelts {
        let (data, value) = names[n];
        let mut dot = false;
        let mut len = 0;
        while len < data.len() {
            if data[len] == b'.' {
                dot = true;
                break;
            }
            len += 1;
        }

        let label = &data[..len];
        curr.push(NgxHashKey {
            key: Some(label.to_vec()),
            key_hash: key(label),
            value,
        });
        let current = curr.len() - 1;

        let dot_len = len + 1;
        if dot {
            len += 1;
        }

        let mut next: Vec<(&[u8], u64)> = Vec::new();
        if data.len() != len {
            next.push((&data[len..], value));
        }

        let mut i = n + 1;
        while i < nelts {
            let (other, other_value) = names[i];
            // ngx_strncmp(names[n].key.data, names[i].key.data, len): both
            // are NUL-terminated in C, so a shorter string compares as NUL.
            let a = |k: usize| data.get(k).copied().unwrap_or(0);
            let b = |k: usize| other.get(k).copied().unwrap_or(0);
            let mut differs = false;
            for k in 0..len {
                if a(k) != b(k) {
                    differs = true;
                    break;
                }
                if a(k) == 0 {
                    break;
                }
            }
            if differs {
                break;
            }
            if !dot && other.len() > len && other[len] != b'.' {
                break;
            }
            // C: next_name->key.len = names[i].key.len - dot_len, which
            // wraps for an exact duplicate of a dot-free name.
            let Some(rest) = other.get(dot_len..) else {
                return Err(NgxHashError::DuplicateWildcardName);
            };
            next.push((rest, other_value));
            i += 1;
        }

        if !next.is_empty() {
            let nested = wildcard_level(pool, temp_pool, init, key, &next, nodes, log)?;
            if data.len() == len {
                nodes[nested].value = value;
            }
            curr[current].value = ((nested as u64) << 2) | if dot { 3 } else { 2 };
        } else if dot {
            curr[current].value |= 1;
        }

        n = i;
    }

    let (hash, mut hash_log) = ngx_hash_init(pool, init, &curr);
    log.append(&mut hash_log);
    nodes.push(NgxWildcardNode {
        hash: hash?,
        value: 0,
    });
    Ok(nodes.len() - 1)
}

impl NgxWildcardHash {
    /// The top-level `ngx_hash_wildcard_t`.
    pub fn root(&self) -> usize {
        self.root
    }
    pub fn node(&self, i: usize) -> &NgxWildcardNode {
        &self.nodes[i]
    }

    /// `ngx_hash_find_wc_head(hwc, name, len)`: 0 is NULL.
    pub fn find_wc_head(&self, pool: &NgxPool, name: &[u8]) -> u64 {
        self.head(self.root, pool, name)
    }

    fn head(&self, node: usize, pool: &NgxPool, name: &[u8]) -> u64 {
        let mut n = name.len();
        while n > 0 {
            if name[n - 1] == b'.' {
                break;
            }
            n -= 1;
        }

        let key = ngx_hash_key(&name[n..]);
        let value = self.nodes[node]
            .hash
            .find(pool, key, &name[n..])
            .unwrap_or(0);

        if value != 0 {
            if value & 2 != 0 {
                let nested = (value >> 2) as usize;
                if n == 0 {
                    if value & 1 != 0 {
                        return 0;
                    }
                    return self.nodes[nested].value;
                }
                let v = self.head(nested, pool, &name[..n - 1]);
                if v != 0 {
                    return v;
                }
                return self.nodes[nested].value;
            }

            if value & 1 != 0 {
                if n == 0 {
                    return 0;
                }
                return value & !3;
            }

            return value;
        }

        self.nodes[node].value
    }

    /// `ngx_hash_find_wc_tail(hwc, name, len)`: 0 is NULL.
    pub fn find_wc_tail(&self, pool: &NgxPool, name: &[u8]) -> u64 {
        self.tail(self.root, pool, name)
    }

    fn tail(&self, node: usize, pool: &NgxPool, name: &[u8]) -> u64 {
        let mut key = 0;
        let mut i = 0;
        while i < name.len() {
            if name[i] == b'.' {
                break;
            }
            key = ngx_hash(key, name[i]);
            i += 1;
        }

        if i == name.len() {
            return 0;
        }

        let value = self.nodes[node]
            .hash
            .find(pool, key, &name[..i])
            .unwrap_or(0);

        if value != 0 {
            if value & 2 != 0 {
                let nested = (value >> 2) as usize;
                let v = self.tail(nested, pool, &name[i + 1..]);
                if v != 0 {
                    return v;
                }
                return self.nodes[nested].value;
            }
            return value;
        }

        self.nodes[node].value
    }
}

/// `ngx_hash_find_combined`: the exact hash, then the leading and the
/// trailing wildcard hashes (`None` where C has no table). 0 is NULL.
pub fn ngx_hash_find_combined(
    pool: &NgxPool,
    exact: Option<&NgxHash>,
    wc_head: Option<&NgxWildcardHash>,
    wc_tail: Option<&NgxWildcardHash>,
    key: u64,
    name: &[u8],
) -> u64 {
    if let Some(hash) = exact {
        if let Some(v) = hash.find(pool, key, name) {
            return v;
        }
    }

    if name.is_empty() {
        return 0;
    }

    if let Some(h) = wc_head {
        let v = h.find_wc_head(pool, name);
        if v != 0 {
            return v;
        }
    }

    if let Some(t) = wc_tail {
        let v = t.find_wc_tail(pool, name);
        if v != 0 {
            return v;
        }
    }

    0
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

    fn dump(w: &NgxWildcardHash, pool: &NgxPool, node: usize) -> String {
        use std::fmt::Write;
        let n = w.node(node);
        let mut s = String::new();
        write!(
            s,
            "{{{}|v{}|{}|",
            render(n.hash.header().unwrap()),
            n.value / 4,
            n.hash.size()
        )
        .unwrap();
        let buckets: Vec<String> = n
            .hash
            .walk(pool)
            .unwrap()
            .into_iter()
            .map(|b| match b {
                None => "-".to_string(),
                Some(NgxHashBucket { elts, end }) => {
                    let mut out = elts.iter().fold(String::new(), |mut out, e| {
                        write!(out, "{}:{}=", e.offset, hex(&e.name)).unwrap();
                        if e.value & 2 != 0 {
                            write!(out, "w{}", e.value & 3).unwrap();
                            out.push_str(&dump(w, pool, (e.value >> 2) as usize));
                        } else {
                            write!(out, "d{}", e.value / 4).unwrap();
                            if e.value & 1 != 0 {
                                out.push_str("/1");
                            }
                        }
                        out.push('+');
                        out
                    });
                    write!(out, "T{end}").unwrap();
                    out
                }
            })
            .collect();
        s.push_str(&buckets.join(";"));
        s.push('}');
        s
    }

    fn names(field: &str) -> Vec<NgxHashKey> {
        if field == "-" {
            return Vec::new();
        }
        field
            .split(';')
            .map(|item| {
                let (h, id) = item.split_once(':').unwrap();
                let key = unhex(h);
                NgxHashKey {
                    key_hash: ngx_hash_key_lc(&key),
                    key: Some(key),
                    value: id.parse::<u64>().unwrap() * 4,
                }
            })
            .collect()
    }

    #[test]
    fn wildcard_hashes_match_4096_original_c_builds() {
        let fixture = include_str!("../tests/fixtures/hash_wildcard.tsv");
        let (mut rows, mut built, mut hits) = (0, 0, 0);

        for (case, line) in fixture.lines().enumerate() {
            let c: Vec<&str> = line.split('\t').collect();
            assert_eq!(c.len(), 22, "fields {case}");
            let split = c[0] == "split";
            let size: usize = c[1].parse().unwrap();
            let plan = if c[2] == "-" {
                NgxAllocFaultPlan::none()
            } else {
                NgxAllocFaultPlan::failing(c[2].split(';').map(|v| v.parse::<u64>().unwrap()))
            };

            let created = NgxPool::with_fault_plan(size, plan).and_then(|p| {
                if split {
                    NgxPool::new(size).map(|t| (p, Some(t)))
                } else {
                    Ok((p, None))
                }
            });
            let (mut pool, mut temp_pool) = match created {
                Ok(pools) => pools,
                Err(NgxSmallPoolError::OutOfMemory) => {
                    assert_eq!(c[9], "NULL", "create {case}");
                    assert_eq!(c[11], "alloc", "create log {case}");
                    rows += 1;
                    continue;
                }
                Err(e) => panic!("unexpected {e:?} {case}"),
            };
            assert_eq!(c[9], "OK", "create {case}");

            let (max_size, bucket_size): (usize, usize) =
                (c[3].parse().unwrap(), c[4].parse().unwrap());
            let init = NgxHashInit {
                max_size,
                bucket_size,
                wildcard_header: true,
            };
            let mut log = Vec::new();

            let (exact, mut l) = ngx_hash_init(&mut pool, &init, &names(c[5]));
            log.append(&mut l);
            let mut results = vec![if exact.is_ok() { "OK" } else { "ERR" }];

            let mut build = |pool: &mut NgxPool, field: &str, log: &mut Vec<NgxHashLog>| {
                let t = match temp_pool.as_mut() {
                    Some(t) => NgxTempPool::Other(t),
                    None => NgxTempPool::Same,
                };
                let (r, mut l) = ngx_hash_wildcard_init(
                    pool,
                    t,
                    max_size,
                    bucket_size,
                    ngx_hash_key_lc,
                    &names(field),
                );
                log.append(&mut l);
                r
            };

            let head = if exact.is_ok() {
                Some(build(&mut pool, c[6], &mut log))
            } else {
                None
            };
            results.push(match &head {
                None => "-",
                Some(Ok(_)) => "OK",
                Some(Err(_)) => "ERR",
            });
            let tail = if matches!(head, Some(Ok(_))) {
                Some(build(&mut pool, c[7], &mut log))
            } else {
                None
            };
            results.push(match &tail {
                None => "-",
                Some(Ok(_)) => "OK",
                Some(Err(_)) => "ERR",
            });
            assert_eq!(results.join(","), c[10], "results {case}");

            let tags: Vec<&str> = log.iter().map(log_tag).collect();
            assert_eq!(
                if tags.is_empty() {
                    "-".to_string()
                } else {
                    tags.join(",")
                },
                c[11],
                "log {case}"
            );

            if let (Ok(exact), Some(Ok(head)), Some(Ok(tail))) = (&exact, &head, &tail) {
                built += 1;
                assert_eq!(dump(head, &pool, head.root()), c[12], "head {case}");
                assert_eq!(dump(tail, &pool, tail.root()), c[13], "tail {case}");

                let lookups: Vec<String> = if c[8] == "-" {
                    Vec::new()
                } else {
                    c[8].split(';')
                        .map(|q| {
                            let name = unhex(q);
                            let a = head.find_wc_head(&pool, &name);
                            let b = tail.find_wc_tail(&pool, &name);
                            let k = ngx_hash_key_lc(&name);
                            let v = ngx_hash_find_combined(
                                &pool,
                                Some(exact),
                                Some(head),
                                Some(tail),
                                k,
                                &name,
                            );
                            if v != 0 {
                                hits += 1;
                            }
                            format!("{}/{}/{}", a / 4, b / 4, v / 4)
                        })
                        .collect()
                };
                assert_eq!(
                    if lookups.is_empty() {
                        "-".to_string()
                    } else {
                        lookups.join(",")
                    },
                    c[14],
                    "lookups {case}"
                );
            } else {
                assert!(c[12..15].iter().all(|&f| f == "-"), "dumps {case}");
            }

            let states = |p: &NgxPool| {
                p.block_states()
                    .map(|(last, failed)| format!("{last}:{failed}"))
                    .collect::<Vec<_>>()
                    .join(",")
            };
            let large: String = pool
                .large_states()
                .map(|l| if l { '1' } else { '0' })
                .collect();
            assert_eq!(pool.max_small().to_string(), c[15], "max {case}");
            assert_eq!(pool.block_count().to_string(), c[16], "blocks {case}");
            assert_eq!(pool.current_block().to_string(), c[17], "current {case}");
            assert_eq!(states(&pool), c[18], "states {case}");
            assert_eq!(
                if large.is_empty() { "-" } else { &large },
                c[19],
                "large {case}"
            );
            let temp_states = temp_pool.as_ref().map_or_else(|| "-".to_string(), states);
            assert_eq!(temp_states, c[20], "temp {case}");
            let calls = pool.native_allocation_calls()
                + temp_pool
                    .as_ref()
                    .map_or(0, |t| t.native_allocation_calls());
            assert_eq!(calls.to_string(), c[21], "calls {case}");
            rows += 1;
        }

        assert_eq!(rows, 4096);
        assert!(
            built > 2000 && hits > 10_000,
            "fixture must exercise lookups"
        );
    }

    #[test]
    fn wildcard_contract_violations_are_refused() {
        let mut pool = NgxPool::new(4096).unwrap();
        let key = |k: &[u8], v: u64| NgxHashKey {
            key: Some(k.to_vec()),
            key_hash: 0,
            value: v,
        };
        let (r, _) = ngx_hash_wildcard_init(
            &mut pool,
            NgxTempPool::Same,
            64,
            128,
            ngx_hash_key_lc,
            &[key(b"com", 5)],
        );
        assert_eq!(r.unwrap_err(), NgxHashError::MisalignedValue);
        let (r, _) = ngx_hash_wildcard_init(
            &mut pool,
            NgxTempPool::Same,
            64,
            128,
            ngx_hash_key_lc,
            &[key(b"com", 4), key(b"com", 8)],
        );
        assert_eq!(r.unwrap_err(), NgxHashError::DuplicateWildcardName);
    }

    #[test]
    fn leading_wildcard_semantics() {
        let mut pool = NgxPool::new(4096).unwrap();
        // "*.example.com" -> "com.example.", ".foo.com" -> "com.foo"
        let names = [
            NgxHashKey {
                key: Some(b"com.example.".to_vec()),
                key_hash: 0,
                value: 4,
            },
            NgxHashKey {
                key: Some(b"com.foo".to_vec()),
                key_hash: 0,
                value: 8,
            },
        ];
        let (w, _) = ngx_hash_wildcard_init(
            &mut pool,
            NgxTempPool::Same,
            64,
            128,
            ngx_hash_key_lc,
            &names,
        );
        let w = w.unwrap();
        assert_eq!(w.find_wc_head(&pool, b"www.example.com"), 4);
        assert_eq!(w.find_wc_head(&pool, b"example.com"), 0);
        assert_eq!(w.find_wc_head(&pool, b"www.foo.com"), 8);
        assert_eq!(w.find_wc_head(&pool, b"foo.com"), 8);
    }
}
