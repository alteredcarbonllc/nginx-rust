//! Port of NGINX `src/core/ngx_array.c` and the inline `ngx_array_init`.
//!
//! An [`NgxArray`] keeps its elements in an allocation of an [`NgxPool`],
//! exactly where the C array would keep them, and reproduces the C growth
//! rules:
//!
//! - it grows *in place* only when its elements end at the cursor of the
//!   pool's **first** block (`pool->d.last`) and the extra bytes fit there;
//! - otherwise it allocates a new region (`2 * nalloc` elements for `push`,
//!   `2 * max(n, nalloc)` for `push_n`), copies the live elements and leaves
//!   the old region in the pool, unfreed, like C;
//! - `destroy` only rewinds `pool->d.last` over the elements and then the
//!   header when they are the last allocations in the first block.
//!
//! Element positions are indices, not pointers; the pool must be passed to
//! every call. Differences from C, all outside the C contract:
//!
//! - `n * size` overflow is rejected with [`NgxArrayError::Overflow`]
//!   before allocating; C wraps (NRS-040).
//! - `push` on an array with `nalloc == 0` that cannot grow in place is
//!   refused with [`NgxArrayError::ZeroCapacityPush`]; C allocates 0 bytes,
//!   keeps `nalloc` at 0 and returns an element outside its allocation
//!   (NRS-041). `push_n` handles `nalloc == 0` correctly in both.

use crate::ngx_palloc::NgxSmallPoolError;
use crate::ngx_palloc_large::{NgxPool, NgxPoolAllocation};

/// `sizeof(ngx_array_t)` on the pinned Linux x86_64 target.
const ARRAY_HEADER: usize = 40;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NgxArrayError {
    /// The pool allocation failed (C returns NULL).
    Pool(NgxSmallPoolError),
    /// The array belongs to another pool.
    ForeignPool,
    /// `n * size` or a derived size overflows `usize` (C would wrap).
    Overflow,
    /// `push` on a zero-capacity array that cannot grow in place (NRS-041).
    ZeroCapacityPush,
}

impl From<NgxSmallPoolError> for NgxArrayError {
    fn from(e: NgxSmallPoolError) -> Self {
        Self::Pool(e)
    }
}

/// `ngx_array_t`: elements of `size` bytes in a pool allocation.
#[derive(Debug)]
pub struct NgxArray {
    pool_id: u64,
    header: Option<NgxPoolAllocation>,
    elts: NgxPoolAllocation,
    nelts: usize,
    size: usize,
    nalloc: usize,
}

impl NgxArray {
    /// `ngx_array_create`: allocates the 40-byte header, then the elements.
    /// If the element allocation fails, the header space stays consumed.
    pub fn create(pool: &mut NgxPool, n: usize, size: usize) -> Result<Self, NgxArrayError> {
        n.checked_mul(size).ok_or(NgxArrayError::Overflow)?;
        let header = pool.palloc(ARRAY_HEADER)?;
        let mut array = Self::init(pool, n, size)?;
        array.header = Some(header);
        Ok(array)
    }

    /// `ngx_array_init` on a caller-owned header: allocates `n * size` bytes.
    pub fn init(pool: &mut NgxPool, n: usize, size: usize) -> Result<Self, NgxArrayError> {
        let bytes = n.checked_mul(size).ok_or(NgxArrayError::Overflow)?;
        let elts = pool.palloc(bytes)?;
        Ok(Self {
            pool_id: pool.pool_id(),
            header: None,
            elts,
            nelts: 0,
            size,
            nalloc: n,
        })
    }

    /// The header allocation of a created array (`None` after `init`).
    pub fn header(&self) -> Option<NgxPoolAllocation> {
        self.header
    }
    /// Current element storage (`a->elts`).
    pub fn elts(&self) -> NgxPoolAllocation {
        self.elts
    }
    pub fn nelts(&self) -> usize {
        self.nelts
    }
    pub fn nalloc(&self) -> usize {
        self.nalloc
    }
    pub fn size(&self) -> usize {
        self.size
    }

    fn check_pool(&self, pool: &NgxPool) -> Result<(), NgxArrayError> {
        if pool.pool_id() == self.pool_id {
            Ok(())
        } else {
            Err(NgxArrayError::ForeignPool)
        }
    }

    /// Moves the first `live` bytes into a new allocation of `bytes` bytes.
    fn relocate(
        &mut self,
        pool: &mut NgxPool,
        bytes: usize,
        live: usize,
    ) -> Result<(), NgxArrayError> {
        let new = pool.palloc(bytes)?;
        let old = pool
            .bytes(self.elts)
            .and_then(|b| b.get(..live))
            .expect("array storage is live")
            .to_vec();
        pool.bytes_mut(new)
            .and_then(|b| b.get_mut(..live))
            .expect("new array storage is large enough")
            .copy_from_slice(&old);
        self.elts = new;
        Ok(())
    }

    /// `ngx_array_push`: returns the index of the new element.
    pub fn push(&mut self, pool: &mut NgxPool) -> Result<usize, NgxArrayError> {
        self.check_pool(pool)?;

        if self.nelts == self.nalloc {
            let bytes = self
                .size
                .checked_mul(self.nalloc)
                .ok_or(NgxArrayError::Overflow)?;

            if let Some(grown) = pool.grow_in_place(self.elts, self.size) {
                self.elts = grown;
                self.nalloc += 1;
            } else {
                if self.nalloc == 0 {
                    return Err(NgxArrayError::ZeroCapacityPush);
                }
                let doubled = bytes.checked_mul(2).ok_or(NgxArrayError::Overflow)?;
                self.relocate(pool, doubled, bytes)?;
                self.nalloc *= 2;
            }
        }

        let index = self.nelts;
        self.nelts += 1;
        Ok(index)
    }

    /// `ngx_array_push_n`: returns the index of the first new element.
    pub fn push_n(&mut self, pool: &mut NgxPool, n: usize) -> Result<usize, NgxArrayError> {
        self.check_pool(pool)?;

        let bytes = n.checked_mul(self.size).ok_or(NgxArrayError::Overflow)?;
        let wanted = self.nelts.checked_add(n).ok_or(NgxArrayError::Overflow)?;

        if wanted > self.nalloc {
            if let Some(grown) = pool.grow_in_place(self.elts, bytes) {
                self.elts = grown;
                self.nalloc += n;
            } else {
                let nalloc = n
                    .max(self.nalloc)
                    .checked_mul(2)
                    .ok_or(NgxArrayError::Overflow)?;
                let total = nalloc
                    .checked_mul(self.size)
                    .ok_or(NgxArrayError::Overflow)?;
                self.relocate(pool, total, self.nelts * self.size)?;
                self.nalloc = nalloc;
            }
        }

        let first = self.nelts;
        self.nelts = wanted;
        Ok(first)
    }

    /// `ngx_array_destroy`: rewinds the first block's cursor over the
    /// elements, then over the header, when each is the last allocation
    /// there. Nothing else is freed (large storage stays until pool destroy).
    pub fn destroy(self, pool: &mut NgxPool) -> Result<(), NgxArrayError> {
        self.check_pool(pool)?;
        pool.release_tail(self.elts);
        if let Some(header) = self.header {
            pool.release_tail(header);
        }
        Ok(())
    }

    /// The `nelts * size` bytes of the live elements.
    pub fn bytes<'a>(&self, pool: &'a NgxPool) -> Option<&'a [u8]> {
        if pool.pool_id() != self.pool_id {
            return None;
        }
        pool.bytes(self.elts)?.get(..self.nelts * self.size)
    }

    /// Mutable view of element `index`.
    pub fn element_mut<'a>(&self, pool: &'a mut NgxPool, index: usize) -> Option<&'a mut [u8]> {
        if pool.pool_id() != self.pool_id || index >= self.nelts {
            return None;
        }
        let start = index * self.size;
        pool.bytes_mut(self.elts)?.get_mut(start..start + self.size)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ngx_palloc::NgxAllocFaultPlan;

    fn render(allocation: NgxPoolAllocation) -> String {
        match allocation {
            NgxPoolAllocation::Small(v) => format!("S{}:{}", v.block(), v.offset()),
            NgxPoolAllocation::Large { slot, .. } => format!("L{slot}"),
        }
    }

    fn pattern(id: usize, index: usize, k: usize) -> u8 {
        ((id * 37 + index * 11 + k * 3 + 1) & 0xff) as u8
    }

    fn fill(pool: &mut NgxPool, array: &NgxArray, id: usize, first: usize, n: usize) {
        for index in first..first + n {
            let element = array.element_mut(pool, index).expect("element is live");
            for (k, byte) in element.iter_mut().enumerate() {
                *byte = pattern(id, index, k);
            }
        }
    }

    fn intact(pool: &NgxPool, array: &NgxArray, id: usize) -> bool {
        let bytes = array.bytes(pool).expect("array is live");
        bytes
            .chunks(array.size().max(1))
            .enumerate()
            .all(|(index, e)| {
                array.size() == 0
                    || e.iter()
                        .enumerate()
                        .all(|(k, &b)| b == pattern(id, index, k))
            })
    }

    enum Slot {
        Failed,
        Destroyed,
        Live(NgxArray),
    }

    #[test]
    fn matches_4096_original_c_array_traces_with_injected_failures() {
        let fixture = include_str!("../tests/fixtures/array.tsv");
        let mut rows = 0;
        let mut moves = 0;

        for (case, line) in fixture.lines().enumerate() {
            let c: Vec<&str> = line.split('\t').collect();
            assert_eq!(c.len(), 12, "fields {case}");
            let size: usize = c[0].parse().unwrap();
            let plan = if c[1] == "-" {
                NgxAllocFaultPlan::none()
            } else {
                NgxAllocFaultPlan::failing(c[1].split(';').map(|v| v.parse::<u64>().unwrap()))
            };

            let mut pool = match NgxPool::with_fault_plan(size, plan) {
                Ok(pool) => pool,
                Err(NgxSmallPoolError::OutOfMemory) => {
                    assert_eq!(c[3], "NULL", "create {case}");
                    assert!(c[4..11].iter().all(|&f| f == "-"), "columns {case}");
                    assert_eq!(c[11], "1", "calls {case}");
                    rows += 1;
                    continue;
                }
                Err(e) => panic!("unexpected create error {e:?} {case}"),
            };
            assert_eq!(c[3], "OK", "create {case}");

            let mut arrays: Vec<Slot> = Vec::new();
            let mut out = Vec::new();

            for op in c[2].split(',') {
                let p: Vec<&str> = op.split(':').collect();
                let num = |i: usize| p[i].parse::<usize>().unwrap();

                let token = match p[0] {
                    "C" | "I" => {
                        let r = if p[0] == "C" {
                            NgxArray::create(&mut pool, num(1), num(2))
                        } else {
                            NgxArray::init(&mut pool, num(1), num(2))
                        };
                        match r {
                            Ok(a) => {
                                let header = a.header().map_or_else(|| "-".to_string(), render);
                                let token = format!("{header}|{}", render(a.elts()));
                                arrays.push(Slot::Live(a));
                                token
                            }
                            Err(NgxArrayError::Pool(NgxSmallPoolError::OutOfMemory)) => {
                                arrays.push(Slot::Failed);
                                "NULL".to_string()
                            }
                            Err(e) => panic!("unexpected {e:?} {case}"),
                        }
                    }
                    "P" | "Q" => {
                        let id = num(1);
                        let Slot::Live(a) = &mut arrays[id] else {
                            panic!("missing array {case}");
                        };
                        let before = a.elts();
                        let n = if p[0] == "Q" { num(2) } else { 1 };
                        let r = if p[0] == "P" {
                            a.push(&mut pool)
                        } else {
                            a.push_n(&mut pool, n)
                        };
                        match r {
                            Ok(first) => {
                                if render(a.elts()) != render(before) {
                                    moves += 1;
                                }
                                fill(&mut pool, a, id, first, n);
                                format!("{}#{first}", render(a.elts()))
                            }
                            Err(NgxArrayError::Pool(NgxSmallPoolError::OutOfMemory)) => {
                                "NULL".to_string()
                            }
                            Err(e) => panic!("unexpected {e:?} {case}"),
                        }
                    }
                    "D" => {
                        let slot = std::mem::replace(&mut arrays[num(1)], Slot::Destroyed);
                        let Slot::Live(a) = slot else {
                            panic!("missing array {case}");
                        };
                        a.destroy(&mut pool).unwrap();
                        "DESTROYED".to_string()
                    }
                    "A" => match pool.palloc(num(1)) {
                        Ok(a) => {
                            pool.bytes_mut(a).unwrap().fill(0x39);
                            render(a)
                        }
                        Err(NgxSmallPoolError::OutOfMemory) => "NULL".to_string(),
                        Err(e) => panic!("unexpected {e:?} {case}"),
                    },
                    other => panic!("unknown op {other} {case}"),
                };
                out.push(token);
            }

            assert_eq!(out.join(","), c[4], "operations {case}");

            let summary: Vec<String> = arrays
                .iter()
                .enumerate()
                .map(|(id, slot)| match slot {
                    Slot::Failed => "X".to_string(),
                    Slot::Destroyed => "D".to_string(),
                    Slot::Live(a) => format!(
                        "{}:{}:{}:{}",
                        render(a.elts()),
                        a.nelts(),
                        a.nalloc(),
                        if intact(&pool, a, id) { "ok" } else { "bad" }
                    ),
                })
                .collect();
            let summary = if summary.is_empty() {
                "-".to_string()
            } else {
                summary.join(";")
            };
            assert_eq!(summary, c[5], "arrays {case}");

            let states: Vec<String> = pool
                .block_states()
                .map(|(last, failed)| format!("{last}:{failed}"))
                .collect();
            let large: String = pool
                .large_states()
                .map(|live| if live { '1' } else { '0' })
                .collect();
            assert_eq!(pool.max_small().to_string(), c[6], "max {case}");
            assert_eq!(pool.block_count().to_string(), c[7], "blocks {case}");
            assert_eq!(pool.current_block().to_string(), c[8], "current {case}");
            assert_eq!(states.join(","), c[9], "states {case}");
            assert_eq!(
                if large.is_empty() { "-" } else { &large },
                c[10],
                "large {case}"
            );
            assert_eq!(
                pool.native_allocation_calls().to_string(),
                c[11],
                "calls {case}"
            );
            rows += 1;
        }

        assert_eq!(rows, 4096);
        assert!(moves > 1000, "fixture must exercise relocation");
    }

    #[test]
    fn grows_in_place_only_at_the_first_block_cursor() {
        let mut pool = NgxPool::new(1024).unwrap();
        let mut a = NgxArray::create(&mut pool, 1, 8).unwrap();
        let start = a.elts();
        for _ in 0..4 {
            a.push(&mut pool).unwrap();
        }
        assert_eq!(render(a.elts()), render(start));
        assert_eq!(a.nalloc(), 4);

        pool.palloc(8).unwrap();
        a.push(&mut pool).unwrap();
        assert_ne!(render(a.elts()), render(start));
        assert_eq!(a.nalloc(), 8);
    }

    #[test]
    fn destroy_rewinds_elements_then_header() {
        let mut pool = NgxPool::new(1024).unwrap();
        let before: Vec<_> = pool.block_states().collect();
        let a = NgxArray::create(&mut pool, 3, 16).unwrap();
        a.destroy(&mut pool).unwrap();
        assert_eq!(pool.block_states().collect::<Vec<_>>(), before);
    }

    #[test]
    fn zero_capacity_push_is_refused_instead_of_writing_out_of_bounds() {
        let mut pool = NgxPool::new(1024).unwrap();
        let mut a = NgxArray::create(&mut pool, 0, 16).unwrap();
        pool.palloc(8).unwrap();
        assert_eq!(a.push(&mut pool), Err(NgxArrayError::ZeroCapacityPush));
        assert_eq!((a.nelts(), a.nalloc()), (0, 0));
        // push_n handles the same array correctly, as in C.
        assert_eq!(a.push_n(&mut pool, 1), Ok(0));
        assert_eq!(a.nalloc(), 2);
    }

    #[test]
    fn overflowing_sizes_are_rejected_before_allocating() {
        let mut pool = NgxPool::new(1024).unwrap();
        let before: Vec<_> = pool.block_states().collect();
        assert_eq!(
            NgxArray::create(&mut pool, usize::MAX, 2).unwrap_err(),
            NgxArrayError::Overflow
        );
        assert_eq!(pool.block_states().collect::<Vec<_>>(), before);
        let mut a = NgxArray::init(&mut pool, 1, 8).unwrap();
        assert_eq!(
            a.push_n(&mut pool, usize::MAX),
            Err(NgxArrayError::Overflow)
        );
    }

    #[test]
    fn foreign_pool_is_rejected() {
        let mut one = NgxPool::new(1024).unwrap();
        let mut two = NgxPool::new(1024).unwrap();
        let mut a = NgxArray::create(&mut one, 2, 8).unwrap();
        assert_eq!(a.push(&mut two), Err(NgxArrayError::ForeignPool));
        assert!(a.bytes(&two).is_none());
        assert_eq!(a.destroy(&mut two), Err(NgxArrayError::ForeignPool));
    }
}
