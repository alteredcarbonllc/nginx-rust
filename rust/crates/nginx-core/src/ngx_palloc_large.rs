//! Safe *behavioral* adapter for NGINX pool large allocations and `ngx_pfree`.
//!
//! Retains the small-pool layout adapter; for sizes above `max`, the original
//! C allocates a separate region and tracks it through `ngx_pool_large_t`
//! records allocated within the small pool. Reused empty records are scanned
//! from the newest, up to five nodes. This Rust adapter models the metadata
//! and borrow/lifetime rules without claiming C pointer/ABI equivalence.
//! Allocations contain initialized bytes (unlike uninitialized C malloc).
//! `ngx_pmemalign` adds independently aligned allocations using a narrowly
//! scoped `std::alloc` wrapper with matching deallocation layout. Small-pool
//! physical block alignment, injected OOM and cleanup remain
//! separate integration work. Stable handles include a generation, so stale
//! large allocation handles are invalid after a record is reused.

use crate::ngx_palloc::{NgxAllocFaultPlan, NgxSmallAllocation, NgxSmallPool, NgxSmallPoolError};
use std::alloc::{Layout, alloc, dealloc};
use std::ptr::NonNull;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NgxPoolAllocation {
    Small(NgxSmallAllocation),
    Large {
        pool_id: u64,
        slot: usize,
        generation: usize,
        len: usize,
    },
}

impl NgxPoolAllocation {
    pub fn large_slot(self) -> Option<usize> {
        match self {
            Self::Large { slot, .. } => Some(slot),
            Self::Small(_) => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NgxFreeResult {
    Freed,
    Declined,
}

/// The `Layout` used to allocate is retained unmodified for deallocation.
/// `ptr` points to at least one allocated byte, even for an empty slice.
struct AlignedMemory {
    ptr: NonNull<u8>,
    layout: Layout,
    len: usize,
}

impl AlignedMemory {
    fn new(len: usize, alignment: usize) -> Result<Self, NgxAlignError> {
        if alignment < core::mem::size_of::<usize>() || !alignment.is_power_of_two() {
            return Err(NgxAlignError::InvalidAlignment);
        }
        // Rust's alloc/dealloc require positive layout sizes; the C call
        // `posix_memalign(align, 0)` may still return a non-null pointer.
        let layout = Layout::from_size_align(len.max(1), alignment)
            .map_err(|_| NgxAlignError::InvalidLayout)?;
        // SAFETY: layout is valid and strictly nonempty.  Initialize all
        // bytes before ever returning a safe slice; unlike C malloc, Rust
        // references may not expose uninitialized bytes.
        let raw = unsafe { alloc(layout) };
        let ptr = NonNull::new(raw).ok_or(NgxAlignError::OutOfMemory)?;
        unsafe { core::ptr::write_bytes(ptr.as_ptr(), 0, layout.size()) };
        Ok(Self { ptr, layout, len })
    }
    fn as_slice(&self) -> &[u8] {
        // SAFETY: the allocation remains live for &self, was fully initialized,
        // and len <= layout.size().
        unsafe { core::slice::from_raw_parts(self.ptr.as_ptr(), self.len) }
    }
    fn as_mut_slice(&mut self) -> &mut [u8] {
        // SAFETY: &mut self exclusively borrows the live allocation. Every
        // byte of the region was initialized when constructed.
        unsafe { core::slice::from_raw_parts_mut(self.ptr.as_ptr(), self.len) }
    }
}
impl Drop for AlignedMemory {
    fn drop(&mut self) {
        // SAFETY: this is the original pointer/layout pair returned by alloc;
        // the owning value is dropped once and no references outlive &mut pool.
        unsafe { dealloc(self.ptr.as_ptr(), self.layout) };
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NgxAlignError {
    InvalidAlignment,
    InvalidLayout,
    OutOfMemory,
    Metadata(NgxSmallPoolError),
}

struct LargeRecord {
    bytes: Option<Box<[u8]>>,
    aligned: Option<AlignedMemory>,
    generation: usize,
}

pub struct NgxPool {
    small: NgxSmallPool,
    large: Vec<LargeRecord>,
    next_generation: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NgxPoolDestroyStats {
    pub freed_blocks: usize,
    pub freed_large: usize,
}

impl NgxPool {
    pub fn new(pool_size: usize) -> Result<Self, NgxSmallPoolError> {
        Self::with_fault_plan(pool_size, NgxAllocFaultPlan::none())
    }

    /// `ngx_create_pool` with injected native allocation failures; see
    /// [`NgxAllocFaultPlan`] for the call numbering.
    pub fn with_fault_plan(
        pool_size: usize,
        plan: NgxAllocFaultPlan,
    ) -> Result<Self, NgxSmallPoolError> {
        Ok(Self {
            small: NgxSmallPool::with_fault_plan(pool_size, plan)?,
            large: Vec::new(),
            next_generation: 1,
        })
    }

    /// Native allocation calls made so far, creation included.
    pub fn native_allocation_calls(&self) -> u64 {
        self.small.native_allocation_calls()
    }

    /// Records a native allocation made by code working on this pool but
    /// outside it, such as the temporary `ngx_alloc()` array of
    /// `ngx_hash_init`, so that it is numbered for the fault plan like C's
    /// `malloc()` call. `Err(OutOfMemory)` if the plan fails it.
    pub(crate) fn native_temporary_allocation(&mut self) -> Result<(), NgxSmallPoolError> {
        self.small.native_allocation()
    }
    pub(crate) fn pool_id(&self) -> u64 {
        self.small.pool_id()
    }
    fn fresh_generation(&mut self) -> usize {
        let current = self.next_generation;
        self.next_generation = current.checked_add(1).expect("large generation exhausted");
        current
    }

    /// NGINX reset frees tracked large allocations, retains all small blocks,
    /// resets all small cursors to the full pool-header offset, and discards
    /// large-record metadata. It does NOT run or clear C cleanup callbacks;
    /// cleanup registration is not yet implemented by this Rust adapter.
    pub fn reset(&mut self) {
        self.large.clear();
        self.small.reset();
    }

    /// Consumes the pool and drops all owned small/large allocations.
    /// Only the no-registered-cleanup path of original C is modeled.
    pub fn destroy(self) -> NgxPoolDestroyStats {
        let stats = NgxPoolDestroyStats {
            freed_blocks: self.small.block_count(),
            freed_large: self.large_states().filter(|&live| live).count(),
        };
        drop(self);
        stats
    }

    pub fn max_small(&self) -> usize {
        self.small.max_small()
    }
    pub fn block_count(&self) -> usize {
        self.small.block_count()
    }
    pub fn current_block(&self) -> usize {
        self.small.current_block()
    }
    pub fn block_states(&self) -> impl Iterator<Item = (usize, usize)> + '_ {
        self.small.block_states()
    }
    pub fn large_states(&self) -> impl Iterator<Item = bool> + '_ {
        self.large
            .iter()
            .map(|r| r.bytes.is_some() || r.aligned.is_some())
    }

    pub fn palloc(&mut self, size: usize) -> Result<NgxPoolAllocation, NgxSmallPoolError> {
        self.allocate(size, false, false)
    }
    pub fn pnalloc(&mut self, size: usize) -> Result<NgxPoolAllocation, NgxSmallPoolError> {
        self.allocate(size, true, false)
    }
    pub fn pcalloc(&mut self, size: usize) -> Result<NgxPoolAllocation, NgxSmallPoolError> {
        self.allocate(size, false, true)
    }

    /// Unlike ordinary `ngx_palloc_large`, the C `ngx_pmemalign` ALWAYS
    /// allocates a fresh ngx_pool_large_t record at the head of its list.
    /// Returns a handle to actually aligned memory, not a synthetic offset.
    /// Invalid POSIX alignment returns an error without changing pool state.
    pub fn pmemalign(
        &mut self,
        size: usize,
        alignment: usize,
    ) -> Result<NgxPoolAllocation, NgxAlignError> {
        // C calls posix_memalign() even for an invalid alignment, so the
        // native call is numbered before the alignment is validated.
        self.small
            .native_allocation()
            .map_err(|_| NgxAlignError::OutOfMemory)?;
        let aligned = AlignedMemory::new(size, alignment)?;
        // Allocate record after backing bytes (matches C error ordering).
        // If this fails, Rust drops the aligned buffer before returning.
        self.small.palloc(16).map_err(NgxAlignError::Metadata)?;
        let slot = self.large.len();
        let generation = self.fresh_generation();
        self.large.push(LargeRecord {
            bytes: None,
            aligned: Some(aligned),
            generation,
        });
        Ok(NgxPoolAllocation::Large {
            pool_id: self.pool_id(),
            slot,
            generation,
            len: size,
        })
    }

    fn allocate(
        &mut self,
        size: usize,
        unaligned: bool,
        zero: bool,
    ) -> Result<NgxPoolAllocation, NgxSmallPoolError> {
        let allocation = if size <= self.small.max_small() {
            NgxPoolAllocation::Small(if unaligned {
                self.small.pnalloc(size)?
            } else {
                self.small.palloc(size)?
            })
        } else {
            self.small.native_allocation()?;
            let mut buffer = Vec::new();
            buffer
                .try_reserve_exact(size)
                .map_err(|_| NgxSmallPoolError::OutOfMemory)?;
            buffer.resize(size, 0);
            let bytes = buffer.into_boxed_slice();
            let generation = self.fresh_generation();
            let slot = if let Some(index) = (0..self.large.len()).rev().take(5).find(|&index| {
                self.large[index].bytes.is_none() && self.large[index].aligned.is_none()
            }) {
                self.large[index].generation = generation;
                self.large[index].bytes = Some(bytes);
                index
            } else {
                // `ngx_palloc_large` allocates ngx_pool_large_t (16-byte C
                // layout) via the *aligned small* allocation path.
                self.small.palloc(16)?;
                let index = self.large.len();
                self.large.push(LargeRecord {
                    bytes: Some(bytes),
                    aligned: None,
                    generation,
                });
                index
            };
            NgxPoolAllocation::Large {
                pool_id: self.pool_id(),
                slot,
                generation: self.large[slot].generation,
                len: size,
            }
        };
        if zero {
            self.bytes_mut(allocation)
                .expect("new allocation is live")
                .fill(0);
        }
        Ok(allocation)
    }

    /// In-place growth at the first block's cursor (see
    /// `NgxSmallPool::grow_at_first_block_tail`). Large allocations never
    /// grow in place: in C their address is not inside the pool block.
    pub(crate) fn grow_in_place(
        &mut self,
        allocation: NgxPoolAllocation,
        extra: usize,
    ) -> Option<NgxPoolAllocation> {
        match allocation {
            NgxPoolAllocation::Small(id) => self
                .small
                .grow_at_first_block_tail(id, extra)
                .map(NgxPoolAllocation::Small),
            NgxPoolAllocation::Large { .. } => None,
        }
    }

    /// Rewinds the first block's cursor over `allocation` if it is the last
    /// allocation there; large allocations are left alone, as in C.
    pub(crate) fn release_tail(&mut self, allocation: NgxPoolAllocation) -> bool {
        match allocation {
            NgxPoolAllocation::Small(id) => self.small.release_at_first_block_tail(id),
            NgxPoolAllocation::Large { .. } => false,
        }
    }

    pub fn pfree(&mut self, allocation: NgxPoolAllocation) -> NgxFreeResult {
        let NgxPoolAllocation::Large {
            pool_id,
            slot,
            generation,
            ..
        } = allocation
        else {
            return NgxFreeResult::Declined;
        };
        if pool_id != self.pool_id() {
            return NgxFreeResult::Declined;
        }
        let Some(record) = self.large.get_mut(slot) else {
            return NgxFreeResult::Declined;
        };
        if record.generation != generation || (record.bytes.is_none() && record.aligned.is_none()) {
            return NgxFreeResult::Declined;
        }
        record.bytes = None;
        record.aligned = None;
        NgxFreeResult::Freed
    }

    pub fn bytes(&self, allocation: NgxPoolAllocation) -> Option<&[u8]> {
        match allocation {
            NgxPoolAllocation::Small(id) => self.small.bytes(id),
            NgxPoolAllocation::Large {
                pool_id,
                slot,
                generation,
                len,
            } => {
                if pool_id != self.pool_id() {
                    return None;
                }
                let record = self.large.get(slot)?;
                if record.generation != generation {
                    return None;
                }
                let b = if let Some(ref bytes) = record.bytes {
                    bytes.as_ref()
                } else {
                    record.aligned.as_ref()?.as_slice()
                };
                b.get(..len)
            }
        }
    }
    pub fn bytes_mut(&mut self, allocation: NgxPoolAllocation) -> Option<&mut [u8]> {
        match allocation {
            NgxPoolAllocation::Small(id) => self.small.bytes_mut(id),
            NgxPoolAllocation::Large {
                pool_id,
                slot,
                generation,
                len,
            } => {
                if pool_id != self.pool_id() {
                    return None;
                }
                let record = self.large.get_mut(slot)?;
                if record.generation != generation {
                    return None;
                }
                let b = if let Some(ref mut bytes) = record.bytes {
                    bytes.as_mut()
                } else {
                    record.aligned.as_mut()?.as_mut_slice()
                };
                b.get_mut(..len)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_original_c_mixed_small_large_allocation_traces() {
        let rows = include_str!("../tests/fixtures/palloc_large.tsv");
        assert_eq!(rows.lines().count(), 8192);
        for (case, row) in rows.lines().enumerate() {
            let f: Vec<_> = row.split('\t').collect();
            assert_eq!(f.len(), 8, "fixture columns {case}");
            let size: usize = f[0].parse().unwrap();
            let mut pool = NgxPool::new(size).unwrap();
            let mut refs = Vec::new();
            let mut outputs = Vec::new();
            for op in f[1].split(',') {
                let (mode, num) = op.split_once(':').unwrap();
                let n: usize = num.parse().unwrap();
                let output = match mode {
                    "A" | "N" | "C" => {
                        let allocation = match mode {
                            "A" => pool.palloc(n),
                            "N" => pool.pnalloc(n),
                            _ => pool.pcalloc(n),
                        }
                        .unwrap();
                        let bytes = pool.bytes_mut(allocation).unwrap();
                        assert_eq!(bytes.len(), n, "byte length {case}");
                        if mode == "C" {
                            assert!(bytes.iter().all(|&v| v == 0), "calloc zero {case}");
                        }
                        bytes.fill(0x39);
                        refs.push(Some(allocation));
                        match allocation {
                            NgxPoolAllocation::Small(s) => format!("S{}:{}", s.block(), s.offset()),
                            NgxPoolAllocation::Large { slot, .. } => format!("L{slot}"),
                        }
                    }
                    "F" => {
                        let allocation = refs[n].expect("free target is an allocation");
                        refs.push(None);
                        match pool.pfree(allocation) {
                            NgxFreeResult::Freed => "OK".to_owned(),
                            NgxFreeResult::Declined => "DECLINED".to_owned(),
                        }
                    }
                    _ => panic!("bad mode {case}"),
                };
                outputs.push(output);
            }
            assert_eq!(pool.max_small(), f[2].parse().unwrap(), "max {case}");
            assert_eq!(pool.block_count(), f[3].parse().unwrap(), "blocks {case}");
            assert_eq!(
                pool.current_block(),
                f[4].parse().unwrap(),
                "current {case}"
            );
            assert_eq!(outputs.join(","), f[5], "operations {case}");
            let states = pool
                .block_states()
                .map(|(l, n)| format!("{l}:{n}"))
                .collect::<Vec<_>>()
                .join(",");
            assert_eq!(states, f[6], "block states {case}");
            let alive = pool
                .large_states()
                .map(|x| if x { '1' } else { '0' })
                .collect::<String>();
            assert_eq!(
                if alive.is_empty() { "-" } else { &alive },
                f[7],
                "large states {case}"
            );
        }
    }

    #[test]
    fn reusing_large_record_invalidates_old_handle() {
        let mut p = NgxPool::new(128).unwrap();
        let first = p.palloc(4096).unwrap();
        assert_eq!(first.large_slot(), Some(0));
        assert_eq!(p.pfree(first), NgxFreeResult::Freed);
        assert_eq!(p.bytes(first), None);
        let second = p.palloc(4096).unwrap();
        assert_eq!(second.large_slot(), Some(0));
        assert_eq!(p.pfree(first), NgxFreeResult::Declined);
        assert_eq!(p.bytes(first), None);
        assert_eq!(p.bytes(second).unwrap().len(), 4096);
    }

    #[test]
    fn pcalloc_zeroes_both_paths_and_small_free_declines() {
        let mut pool = NgxPool::new(128).unwrap();
        let a = pool.pcalloc(24).unwrap();
        let b = pool.pcalloc(1024).unwrap();
        assert!(pool.bytes(a).unwrap().iter().all(|&v| v == 0));
        assert!(pool.bytes(b).unwrap().iter().all(|&v| v == 0));
        assert_eq!(pool.pfree(a), NgxFreeResult::Declined);
        assert_eq!(pool.pfree(b), NgxFreeResult::Freed);
        assert_eq!(pool.pfree(b), NgxFreeResult::Declined);
    }

    #[test]
    fn matches_unmodified_c_pmemalign_and_mixed_record_traces() {
        let rows = include_str!("../tests/fixtures/palloc_memalign.tsv");
        assert_eq!(rows.lines().count(), 8192);
        for (case, row) in rows.lines().enumerate() {
            let f: Vec<_> = row.split('\t').collect();
            assert_eq!(f.len(), 8, "fixture columns {case}");
            let size: usize = f[0].parse().unwrap();
            let mut pool = NgxPool::new(size).unwrap();
            let mut refs: Vec<Option<NgxPoolAllocation>> = Vec::new();
            let mut outputs = Vec::new();
            for op in f[1].split(',') {
                let parts: Vec<_> = op.split(':').collect();
                let mode = parts[0];
                let n: usize = parts.last().unwrap().parse().unwrap();
                let output = match mode {
                    "A" | "N" | "C" | "M" => {
                        let aligned = mode == "M";
                        let alignment = if aligned {
                            parts[1].parse().unwrap()
                        } else {
                            0
                        };
                        let result = match mode {
                            "A" => pool.palloc(n).ok(),
                            "N" => pool.pnalloc(n).ok(),
                            "C" => pool.pcalloc(n).ok(),
                            _ => {
                                let v = pool.pmemalign(n, alignment);
                                if alignment < core::mem::size_of::<usize>()
                                    || !alignment.is_power_of_two()
                                {
                                    assert!(matches!(v, Err(NgxAlignError::InvalidAlignment)));
                                }
                                v.ok()
                            }
                        };
                        refs.push(result);
                        if let Some(id) = result {
                            let b = pool.bytes_mut(id).unwrap();
                            assert_eq!(b.len(), n, "byte length {case}");
                            if aligned {
                                assert_eq!(
                                    (b.as_ptr() as usize) % alignment,
                                    0,
                                    "physical align {case}"
                                );
                            }
                            if mode == "C" {
                                assert!(b.iter().all(|&v| v == 0), "calloc zeros {case}");
                            }
                            b.fill(0x39);
                            match id {
                                NgxPoolAllocation::Small(v) => {
                                    format!("S{}:{}", v.block(), v.offset())
                                }
                                NgxPoolAllocation::Large { slot, .. } => {
                                    if aligned {
                                        format!("L{slot}@0")
                                    } else {
                                        format!("L{slot}")
                                    }
                                }
                            }
                        } else {
                            assert!(aligned, "unexpected allocation failure {case}");
                            "ERR".to_owned()
                        }
                    }
                    "F" => {
                        let target = refs[n].expect("free must refer to live allocation");
                        refs.push(None);
                        match pool.pfree(target) {
                            NgxFreeResult::Freed => "OK".to_owned(),
                            NgxFreeResult::Declined => "DECLINED".to_owned(),
                        }
                    }
                    _ => panic!("bad operation {case}"),
                };
                outputs.push(output);
            }
            assert_eq!(pool.max_small(), f[2].parse().unwrap(), "max {case}");
            assert_eq!(pool.block_count(), f[3].parse().unwrap(), "blocks {case}");
            assert_eq!(
                pool.current_block(),
                f[4].parse().unwrap(),
                "current {case}"
            );
            assert_eq!(outputs.join(","), f[5], "operation trace {case}");
            let states = pool
                .block_states()
                .map(|(last, failed)| format!("{last}:{failed}"))
                .collect::<Vec<_>>()
                .join(",");
            assert_eq!(states, f[6], "small-block states {case}");
            let active = pool
                .large_states()
                .map(|live| if live { '1' } else { '0' })
                .collect::<String>();
            assert_eq!(
                if active.is_empty() { "-" } else { &active },
                f[7],
                "large records {case}"
            );
        }
    }

    #[test]
    fn aligned_allocation_uses_new_record_not_recycled_record() {
        let mut pool = NgxPool::new(128).unwrap();
        let a = pool.palloc(1024).unwrap();
        assert_eq!(a.large_slot(), Some(0));
        assert_eq!(pool.pfree(a), NgxFreeResult::Freed);
        let b = pool.pmemalign(0, 4096).unwrap();
        assert_eq!(b.large_slot(), Some(1));
        assert_eq!(pool.bytes(b).unwrap().as_ptr() as usize % 4096, 0);
        let c = pool.palloc(1024).unwrap();
        assert_eq!(c.large_slot(), Some(0));
        assert_eq!(pool.pfree(b), NgxFreeResult::Freed);
        assert!(pool.bytes(b).is_none());
        assert_eq!(pool.pfree(a), NgxFreeResult::Declined);
    }

    #[test]
    fn invalid_alignment_does_not_modify_pool() {
        let mut pool = NgxPool::new(128).unwrap();
        let before = pool.block_states().collect::<Vec<_>>();
        for alignment in [0, 1, 4, 24, 31] {
            assert!(matches!(
                pool.pmemalign(32, alignment),
                Err(NgxAlignError::InvalidAlignment)
            ));
        }
        assert_eq!(pool.block_states().collect::<Vec<_>>(), before);
        assert_eq!(pool.large_states().count(), 0);
        let v = pool.pmemalign(15, 64).unwrap();
        assert_eq!(pool.bytes(v).unwrap().as_ptr() as usize % 64, 0);
        assert_eq!(pool.pfree(v), NgxFreeResult::Freed);
    }

    #[test]
    fn foreign_large_and_aligned_handles_cannot_read_modify_or_free() {
        let mut a = NgxPool::new(128).unwrap();
        let mut b = NgxPool::new(128).unwrap();
        let first = a.palloc(2048).unwrap();
        let second = b.palloc(2048).unwrap();
        assert_eq!(first.large_slot(), second.large_slot());
        assert_ne!(first, second);
        b.bytes_mut(second).unwrap().fill(0x37);
        assert!(b.bytes(first).is_none());
        assert!(b.bytes_mut(first).is_none());
        assert_eq!(b.pfree(first), NgxFreeResult::Declined);
        assert_eq!(b.bytes(second).unwrap(), &[0x37; 2048]);
        assert_eq!(b.pfree(second), NgxFreeResult::Freed);

        let aligned_a = a.pmemalign(32, 64).unwrap();
        let aligned_b = b.pmemalign(32, 64).unwrap();
        assert_eq!(aligned_a.large_slot(), aligned_b.large_slot());
        assert!(b.bytes(aligned_a).is_none());
        assert_eq!(b.pfree(aligned_a), NgxFreeResult::Declined);
        assert_eq!((b.bytes(aligned_b).unwrap().as_ptr() as usize) % 64, 0);
        assert_eq!(b.pfree(aligned_b), NgxFreeResult::Freed);
    }
}
