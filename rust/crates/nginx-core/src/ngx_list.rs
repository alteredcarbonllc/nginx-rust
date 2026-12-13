//! Port of NGINX `src/core/ngx_list.c` and the inline `ngx_list_init`.
//!
//! An [`NgxList`] is a chain of parts of `nalloc` elements each, all in
//! allocations of one [`NgxPool`]. As in C:
//!
//! - `create` allocates the 56-byte `ngx_list_t` header, then the first
//!   part's elements; `init` uses a caller-owned header;
//! - `push` appends to the last part; when it is full it allocates a 24-byte
//!   `ngx_list_part_t`, then `nalloc * size` bytes of elements, and links the
//!   part only if both succeed (a failed element allocation leaves the part
//!   header consumed and the list unchanged);
//! - nothing is ever moved or freed before the pool is destroyed.
//!
//! Element positions are (part, index) pairs. Differences from C, outside
//! the C contract:
//!
//! - `n * size` overflow is rejected with [`NgxListError::Overflow`]
//!   before allocating; C wraps (NRS-042).
//! - `push` on a list with `nalloc == 0` is refused with
//!   [`NgxListError::ZeroCapacityPush`]; C links a 0-byte part and returns
//!   elements outside it (NRS-042).

use crate::ngx_palloc::NgxSmallPoolError;
use crate::ngx_palloc_large::{NgxPool, NgxPoolAllocation};

/// `sizeof(ngx_list_t)` on the pinned Linux x86_64 target.
const LIST_HEADER: usize = 56;
/// `sizeof(ngx_list_part_t)` on the pinned Linux x86_64 target.
const PART_HEADER: usize = 24;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NgxListError {
    /// The pool allocation failed (C returns NULL).
    Pool(NgxSmallPoolError),
    /// The list belongs to another pool.
    ForeignPool,
    /// `nalloc * size` overflows `usize` (C would wrap).
    Overflow,
    /// `push` on a list created with `n == 0` (NRS-042).
    ZeroCapacityPush,
}

impl From<NgxSmallPoolError> for NgxListError {
    fn from(e: NgxSmallPoolError) -> Self {
        Self::Pool(e)
    }
}

/// One `ngx_list_part_t`.
#[derive(Clone, Copy, Debug)]
pub struct NgxListPart {
    header: Option<NgxPoolAllocation>,
    elts: NgxPoolAllocation,
    nelts: usize,
}

impl NgxListPart {
    /// Header allocation; `None` for the part embedded in `ngx_list_t`.
    pub fn header(&self) -> Option<NgxPoolAllocation> {
        self.header
    }
    pub fn elts(&self) -> NgxPoolAllocation {
        self.elts
    }
    pub fn nelts(&self) -> usize {
        self.nelts
    }
}

/// Where `push` placed the new element.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NgxListSlot {
    pub part: usize,
    pub index: usize,
    /// A new part was linked for this element.
    pub new_part: bool,
}

/// `ngx_list_t`.
#[derive(Debug)]
pub struct NgxList {
    pool_id: u64,
    header: Option<NgxPoolAllocation>,
    parts: Vec<NgxListPart>,
    size: usize,
    nalloc: usize,
}

impl NgxList {
    /// `ngx_list_create`: header, then the first part's elements. If the
    /// elements cannot be allocated the header space stays consumed.
    pub fn create(pool: &mut NgxPool, n: usize, size: usize) -> Result<Self, NgxListError> {
        n.checked_mul(size).ok_or(NgxListError::Overflow)?;
        let header = pool.palloc(LIST_HEADER)?;
        let mut list = Self::init(pool, n, size)?;
        list.header = Some(header);
        Ok(list)
    }

    /// `ngx_list_init` on a caller-owned header.
    pub fn init(pool: &mut NgxPool, n: usize, size: usize) -> Result<Self, NgxListError> {
        let bytes = n.checked_mul(size).ok_or(NgxListError::Overflow)?;
        let elts = pool.palloc(bytes)?;
        Ok(Self {
            pool_id: pool.pool_id(),
            header: None,
            parts: vec![NgxListPart {
                header: None,
                elts,
                nelts: 0,
            }],
            size,
            nalloc: n,
        })
    }

    pub fn header(&self) -> Option<NgxPoolAllocation> {
        self.header
    }
    pub fn parts(&self) -> &[NgxListPart] {
        &self.parts
    }
    pub fn size(&self) -> usize {
        self.size
    }
    pub fn nalloc(&self) -> usize {
        self.nalloc
    }
    /// Total elements over all parts.
    pub fn len(&self) -> usize {
        self.parts.iter().map(|p| p.nelts).sum()
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// `ngx_list_push`.
    pub fn push(&mut self, pool: &mut NgxPool) -> Result<NgxListSlot, NgxListError> {
        if pool.pool_id() != self.pool_id {
            return Err(NgxListError::ForeignPool);
        }
        if self.nalloc == 0 {
            return Err(NgxListError::ZeroCapacityPush);
        }

        let mut new_part = false;
        let last = self.parts.last().expect("a list always has a part");

        if last.nelts == self.nalloc {
            let bytes = self
                .nalloc
                .checked_mul(self.size)
                .ok_or(NgxListError::Overflow)?;
            let header = pool.palloc(PART_HEADER)?;
            let elts = pool.palloc(bytes)?;
            self.parts.push(NgxListPart {
                header: Some(header),
                elts,
                nelts: 0,
            });
            new_part = true;
        }

        let part = self.parts.len() - 1;
        let last = &mut self.parts[part];
        let index = last.nelts;
        last.nelts += 1;
        Ok(NgxListSlot {
            part,
            index,
            new_part,
        })
    }

    /// Mutable view of one element.
    pub fn element_mut<'a>(
        &self,
        pool: &'a mut NgxPool,
        part: usize,
        index: usize,
    ) -> Option<&'a mut [u8]> {
        if pool.pool_id() != self.pool_id {
            return None;
        }
        let p = self.parts.get(part)?;
        if index >= p.nelts {
            return None;
        }
        let start = index * self.size;
        pool.bytes_mut(p.elts)?.get_mut(start..start + self.size)
    }

    /// Elements in list order, as the iteration loop in `ngx_list.h` visits
    /// them.
    pub fn elements<'a>(&'a self, pool: &'a NgxPool) -> Option<Vec<&'a [u8]>> {
        if pool.pool_id() != self.pool_id {
            return None;
        }
        let mut out = Vec::with_capacity(self.len());
        for part in &self.parts {
            let bytes = pool.bytes(part.elts)?;
            for i in 0..part.nelts {
                out.push(bytes.get(i * self.size..(i + 1) * self.size)?);
            }
        }
        Some(out)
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

    fn pattern(id: usize, seq: usize, k: usize) -> u8 {
        ((id * 37 + seq * 11 + k * 3 + 1) & 0xff) as u8
    }

    #[test]
    fn matches_4096_original_c_list_traces_with_injected_failures() {
        let fixture = include_str!("../tests/fixtures/list.tsv");
        let mut rows = 0;
        let mut new_parts = 0;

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

            let mut lists: Vec<Option<(NgxList, usize)>> = Vec::new();
            let mut out = Vec::new();

            for op in c[2].split(',') {
                let p: Vec<&str> = op.split(':').collect();
                let num = |i: usize| p[i].parse::<usize>().unwrap();

                let token = match p[0] {
                    "C" | "I" => {
                        let r = if p[0] == "C" {
                            NgxList::create(&mut pool, num(1), num(2))
                        } else {
                            NgxList::init(&mut pool, num(1), num(2))
                        };
                        match r {
                            Ok(l) => {
                                let header = l.header().map_or_else(|| "-".to_string(), render);
                                let token = format!("{header}|{}", render(l.parts()[0].elts()));
                                lists.push(Some((l, 0)));
                                token
                            }
                            Err(NgxListError::Pool(NgxSmallPoolError::OutOfMemory)) => {
                                lists.push(None);
                                "NULL".to_string()
                            }
                            Err(e) => panic!("unexpected {e:?} {case}"),
                        }
                    }
                    "P" => {
                        let id = num(1);
                        let (l, count) = lists[id].as_mut().expect("live list");
                        match l.push(&mut pool) {
                            Ok(slot) => {
                                let element = l
                                    .element_mut(&mut pool, slot.part, slot.index)
                                    .expect("new element");
                                for (k, b) in element.iter_mut().enumerate() {
                                    *b = pattern(id, *count, k);
                                }
                                *count += 1;
                                let part = l.parts()[slot.part];
                                if slot.new_part {
                                    new_parts += 1;
                                    format!(
                                        "+{}|{}#{}",
                                        render(part.header().unwrap()),
                                        render(part.elts()),
                                        slot.index
                                    )
                                } else {
                                    format!("{}#{}", render(part.elts()), slot.index)
                                }
                            }
                            Err(NgxListError::Pool(NgxSmallPoolError::OutOfMemory)) => {
                                "NULL".to_string()
                            }
                            Err(e) => panic!("unexpected {e:?} {case}"),
                        }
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

            let summary: Vec<String> = lists
                .iter()
                .enumerate()
                .map(|(id, slot)| match slot {
                    None => "X".to_string(),
                    Some((l, _)) => {
                        let parts: Vec<String> = l
                            .parts()
                            .iter()
                            .map(|p| format!("{}/{}", render(p.elts()), p.nelts()))
                            .collect();
                        let ok = l
                            .elements(&pool)
                            .unwrap()
                            .iter()
                            .enumerate()
                            .all(|(seq, e)| {
                                e.iter().enumerate().all(|(k, &b)| b == pattern(id, seq, k))
                            });
                        format!("{}:{}", parts.join("+"), if ok { "ok" } else { "bad" })
                    }
                })
                .collect();
            let summary = if summary.is_empty() {
                "-".to_string()
            } else {
                summary.join(";")
            };
            assert_eq!(summary, c[5], "lists {case}");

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
        assert!(new_parts > 1000, "fixture must exercise new parts");
    }

    #[test]
    fn failed_part_elements_leave_header_consumed_and_list_unchanged() {
        // Native calls: 0 creates the pool, 1 is the first part's 1000-byte
        // (large) elements, 2 would be the second part's elements and fails.
        // The 24-byte part header is small and needs no native call.
        let mut pool = NgxPool::with_fault_plan(1024, NgxAllocFaultPlan::failing([2])).unwrap();
        let mut l = NgxList::init(&mut pool, 1, 1000).unwrap();
        l.push(&mut pool).unwrap();
        let before: Vec<_> = pool.block_states().collect();

        assert_eq!(
            l.push(&mut pool),
            Err(NgxListError::Pool(NgxSmallPoolError::OutOfMemory))
        );
        assert_eq!(l.parts().len(), 1);
        assert_eq!(l.len(), 1);
        let after: Vec<_> = pool.block_states().collect();
        assert_eq!(after[0].0, before[0].0 + PART_HEADER);
        assert_eq!(pool.native_allocation_calls(), 3);
    }

    #[test]
    fn zero_capacity_push_is_refused() {
        let mut pool = NgxPool::new(1024).unwrap();
        let mut l = NgxList::create(&mut pool, 0, 16).unwrap();
        let before: Vec<_> = pool.block_states().collect();
        assert_eq!(l.push(&mut pool), Err(NgxListError::ZeroCapacityPush));
        assert_eq!(pool.block_states().collect::<Vec<_>>(), before);
        assert!(l.is_empty());
    }

    #[test]
    fn overflow_and_foreign_pool_are_rejected() {
        let mut one = NgxPool::new(1024).unwrap();
        let mut two = NgxPool::new(1024).unwrap();
        assert_eq!(
            NgxList::create(&mut one, usize::MAX, 2).unwrap_err(),
            NgxListError::Overflow
        );
        let mut l = NgxList::init(&mut one, 2, 8).unwrap();
        assert_eq!(l.push(&mut two), Err(NgxListError::ForeignPool));
        assert!(l.elements(&two).is_none());
    }
}
