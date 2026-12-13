//! Small-block allocation *layout* adapter for NGINX `ngx_palloc.c`.
//!
//! The original C stores blocks in 16-byte-aligned native allocations.
//! This safe Rust adapter now uses 16-byte-aligned owned small-block storage
//! and describes allocations as (pool identity, block index, offset, length)
//! handles. The offsets match the pinned Linux x86_64 C reference.
//! This is not a raw-pointer/C ABI replacement: native pool headers and
//! C pointer aliasing are still represented by Rust-owned storage and handles.

use std::ops::{Deref, DerefMut};
use std::sync::atomic::{AtomicU64, Ordering};

// An identifier is unique for each live pool instance, including pools with
// identical size, layout and reset epoch. Exhaustion panics rather than reuse.
static NEXT_POOL_ID: AtomicU64 = AtomicU64::new(1);

fn fresh_pool_id() -> u64 {
    NEXT_POOL_ID
        .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |id| id.checked_add(1))
        .expect("pool identity space exhausted")
}

const FIRST_HEADER: usize = 80; // sizeof(ngx_pool_t) on pinned x86_64 ABI
const FOLLOWING_HEADER: usize = 32; // sizeof(ngx_pool_data_t)
const MIN_POOL_SIZE: usize = 112; // aligned(80 + 2*16, 16)
const SMALL_MAX: usize = 4095; // ngx_pagesize - 1 on reference target
const WORD_ALIGN: usize = 8; // sizeof(uintptr_t) on reference target
const POOL_ALIGNMENT: usize = 16; // NGX_POOL_ALIGNMENT on reference target
// A boxed u128 slice has the required minimum alignment on the pinned target.
// Fail at compile time instead of silently weakening the guarantee elsewhere.
const _: () = assert!(core::mem::align_of::<u128>() >= POOL_ALIGNMENT);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NgxSmallPoolError {
    InvalidPoolSize,
    NeedsLargeAllocation,
    OutOfMemory,
}

/// Deterministic native-allocation failure plan for a pool.
///
/// The C pool makes one native allocation per `ngx_create_pool`, new small
/// block, large buffer and `ngx_pmemalign` buffer (`posix_memalign()` or
/// `malloc()`). The Rust pools number the same events from 0 for the pool's
/// lifetime, creation included, and fail the listed calls as if the native
/// allocator had returned NULL. Rust-internal metadata growth is not a C
/// allocation and is not numbered.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NgxAllocFaultPlan {
    failing: Vec<u64>,
}

impl NgxAllocFaultPlan {
    /// No injected failures.
    pub fn none() -> Self {
        Self::default()
    }

    /// Fail the native allocation calls with these 0-based numbers.
    pub fn failing(calls: impl IntoIterator<Item = u64>) -> Self {
        let mut failing: Vec<u64> = calls.into_iter().collect();
        failing.sort_unstable();
        failing.dedup();
        Self { failing }
    }

    fn fails(&self, call: u64) -> bool {
        self.failing.binary_search(&call).is_ok()
    }
}

/// Numbers native allocation calls and applies an [`NgxAllocFaultPlan`].
#[derive(Clone, Debug, Default)]
struct NativeAllocCounter {
    plan: NgxAllocFaultPlan,
    calls: u64,
}

impl NativeAllocCounter {
    /// Records one native allocation call; `false` if it is planned to fail.
    fn attempt(&mut self) -> bool {
        let call = self.calls;
        self.calls = call
            .checked_add(1)
            .expect("native allocation counter exhausted");
        !self.plan.fails(call)
    }
}

/// Stable, non-pointer identity for a single small-pool allocation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NgxSmallAllocation {
    pool_id: u64,
    block: usize,
    offset: usize,
    len: usize,
    epoch: usize,
}

impl NgxSmallAllocation {
    pub fn block(&self) -> usize {
        self.block
    }
    pub fn offset(&self) -> usize {
        self.offset
    }
    pub fn len(&self) -> usize {
        self.len
    }
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
}

/// Backing allocation is aligned to at least 16 bytes on the pinned target.
/// Only `len` bytes are exposed; the rounded-up u128 padding is inaccessible.
/// The owning Box frees storage without a manual allocator or unsafe Drop.
struct AlignedBlockStorage {
    words: Box<[u128]>,
    len: usize,
}

impl AlignedBlockStorage {
    fn new(len: usize) -> Result<Self, NgxSmallPoolError> {
        let count = len.div_ceil(POOL_ALIGNMENT);
        let mut words = Vec::new();
        words
            .try_reserve_exact(count)
            .map_err(|_| NgxSmallPoolError::OutOfMemory)?;
        words.resize(count, 0_u128);
        Ok(Self {
            words: words.into_boxed_slice(),
            len,
        })
    }
}

impl Deref for AlignedBlockStorage {
    type Target = [u8];

    fn deref(&self) -> &Self::Target {
        // SAFETY: u128 backing memory has at least the target 16-byte alignment,
        // every word is initialized, and len <= words.len() * 16. The Box owns
        // the region for this borrow. u8 has alignment one.
        unsafe { core::slice::from_raw_parts(self.words.as_ptr().cast::<u8>(), self.len) }
    }
}

impl DerefMut for AlignedBlockStorage {
    fn deref_mut(&mut self) -> &mut Self::Target {
        // SAFETY: &mut self is an exclusive borrow of initialized, owned words;
        // the exposed length excludes all rounding padding.
        unsafe { core::slice::from_raw_parts_mut(self.words.as_mut_ptr().cast::<u8>(), self.len) }
    }
}

struct Block {
    storage: AlignedBlockStorage,
    last: usize,
    failed: usize,
}

impl Block {
    fn new(size: usize, last: usize) -> Result<Self, NgxSmallPoolError> {
        Ok(Self {
            storage: AlignedBlockStorage::new(size)?,
            last,
            failed: 0,
        })
    }
}

/// Memory-safe model of the original small-block fast path.
///
/// Allocation handles remain meaningful while this pool exists. Access to
/// their bytes requires borrowing the pool; a caller cannot retain a mutable
/// allocation slice while allocating new blocks. Reset revokes old handles;
/// destroy drops owned storage. These rules are safer but not C-ABI equal.
pub struct NgxSmallPool {
    pool_id: u64,
    pool_size: usize,
    max: usize,
    current: usize,
    epoch: usize,
    blocks: Vec<Block>,
    native: NativeAllocCounter,
}

impl NgxSmallPool {
    /// Model `ngx_create_pool` for the verified 64-bit, 4096-page configuration.
    pub fn new(pool_size: usize) -> Result<Self, NgxSmallPoolError> {
        Self::with_fault_plan(pool_size, NgxAllocFaultPlan::none())
    }

    /// `ngx_create_pool` with injected native allocation failures; call 0 is
    /// the pool's own block. Returns `OutOfMemory` when it fails, like NULL.
    pub fn with_fault_plan(
        pool_size: usize,
        plan: NgxAllocFaultPlan,
    ) -> Result<Self, NgxSmallPoolError> {
        if pool_size < MIN_POOL_SIZE {
            return Err(NgxSmallPoolError::InvalidPoolSize);
        }
        let mut native = NativeAllocCounter { plan, calls: 0 };
        if !native.attempt() {
            return Err(NgxSmallPoolError::OutOfMemory);
        }
        let first = Block::new(pool_size, FIRST_HEADER)?;
        Ok(Self {
            pool_id: fresh_pool_id(),
            pool_size,
            max: (pool_size - FIRST_HEADER).min(SMALL_MAX),
            current: 0,
            epoch: 1,
            blocks: vec![first],
            native,
        })
    }

    /// Native allocation calls made so far, creation included.
    pub fn native_allocation_calls(&self) -> u64 {
        self.native.calls
    }

    /// Records a native allocation call made on behalf of this pool (large
    /// and aligned buffers); `Err(OutOfMemory)` if the plan fails it.
    pub(crate) fn native_allocation(&mut self) -> Result<(), NgxSmallPoolError> {
        if self.native.attempt() {
            Ok(())
        } else {
            Err(NgxSmallPoolError::OutOfMemory)
        }
    }

    pub(crate) fn pool_id(&self) -> u64 {
        self.pool_id
    }
    pub fn max_small(&self) -> usize {
        self.max
    }
    pub fn current_block(&self) -> usize {
        self.current
    }
    pub fn block_count(&self) -> usize {
        self.blocks.len()
    }
    pub fn block_states(&self) -> impl Iterator<Item = (usize, usize)> + '_ {
        self.blocks.iter().map(|b| (b.last, b.failed))
    }

    /// NGINX `ngx_palloc`: align small allocations to `NGX_ALIGNMENT`.
    pub fn palloc(&mut self, size: usize) -> Result<NgxSmallAllocation, NgxSmallPoolError> {
        self.allocate(size, true)
    }

    /// NGINX `ngx_pnalloc`: do not align small allocations.
    pub fn pnalloc(&mut self, size: usize) -> Result<NgxSmallAllocation, NgxSmallPoolError> {
        self.allocate(size, false)
    }

    fn allocate(
        &mut self,
        size: usize,
        aligned: bool,
    ) -> Result<NgxSmallAllocation, NgxSmallPoolError> {
        if size > self.max {
            return Err(NgxSmallPoolError::NeedsLargeAllocation);
        }

        for index in self.current..self.blocks.len() {
            let block = &mut self.blocks[index];
            let offset = if aligned {
                (block.last + (WORD_ALIGN - 1)) & !(WORD_ALIGN - 1)
            } else {
                block.last
            };
            if offset <= self.pool_size && size <= self.pool_size - offset {
                block.last = offset + size;
                return Ok(NgxSmallAllocation {
                    pool_id: self.pool_id,
                    block: index,
                    offset,
                    len: size,
                    epoch: self.epoch,
                });
            }
        }

        // C creates the new block before modifying the failed counters.
        // If allocating its backing bytes fails, leave this pool unchanged.
        self.native_allocation()?;
        let block = Block::new(self.pool_size, FOLLOWING_HEADER + size)?;
        for index in self.current..self.blocks.len().saturating_sub(1) {
            let b = &mut self.blocks[index];
            let was = b.failed;
            b.failed = b.failed.wrapping_add(1);
            if was > 4 {
                self.current = index + 1;
            }
        }
        let index = self.blocks.len();
        self.blocks.push(block);
        Ok(NgxSmallAllocation {
            pool_id: self.pool_id,
            block: index,
            offset: FOLLOWING_HEADER,
            len: size,
            epoch: self.epoch,
        })
    }

    /// `ngx_array` in-place growth: if `id` ends exactly at the *first*
    /// block's cursor (C `pool->d.last`, not `pool->current`) and `extra`
    /// more bytes fit before that block's end, advance the cursor and return
    /// the enlarged allocation. Otherwise the pool is unchanged.
    pub(crate) fn grow_at_first_block_tail(
        &mut self,
        id: NgxSmallAllocation,
        extra: usize,
    ) -> Option<NgxSmallAllocation> {
        if id.pool_id != self.pool_id || id.epoch != self.epoch || id.block != 0 {
            return None;
        }
        let end = id.offset.checked_add(id.len)?;
        let block = self.blocks.first_mut()?;
        if end != block.last {
            return None;
        }
        let last = block.last.checked_add(extra)?;
        if last > self.pool_size {
            return None;
        }
        block.last = last;
        Some(NgxSmallAllocation {
            len: id.len + extra,
            ..id
        })
    }

    /// `ngx_array_destroy` rewind: if `id` ends exactly at the first block's
    /// cursor, move the cursor back to the start of `id`.
    pub(crate) fn release_at_first_block_tail(&mut self, id: NgxSmallAllocation) -> bool {
        if id.pool_id != self.pool_id || id.epoch != self.epoch || id.block != 0 {
            return false;
        }
        let Some(end) = id.offset.checked_add(id.len) else {
            return false;
        };
        let Some(block) = self.blocks.first_mut() else {
            return false;
        };
        if end != block.last {
            return false;
        }
        block.last = id.offset;
        true
    }

    /// NGINX reset keeps every block, but starts all block cursors at
    /// `sizeof(ngx_pool_t)` (80), even secondary blocks previously starting
    /// at 32. Epoch invalidates every previously issued small handle.
    pub fn reset(&mut self) {
        self.epoch = self.epoch.checked_add(1).expect("pool epoch exhausted");
        self.current = 0;
        for block in &mut self.blocks {
            block.last = FIRST_HEADER;
            block.failed = 0;
        }
    }

    /// Borrow actual bytes belonging to an allocation. Bytes are zeroed at
    /// construction (unlike NGINX's uninitialized pool memory); the tests
    /// compare layout, not the uninitialized byte contents of the C original.
    pub fn bytes(&self, id: NgxSmallAllocation) -> Option<&[u8]> {
        if id.pool_id != self.pool_id || id.epoch != self.epoch {
            return None;
        }
        self.blocks
            .get(id.block)?
            .storage
            .get(id.offset..id.offset.checked_add(id.len)?)
    }
    pub fn bytes_mut(&mut self, id: NgxSmallAllocation) -> Option<&mut [u8]> {
        if id.pool_id != self.pool_id || id.epoch != self.epoch {
            return None;
        }
        self.blocks
            .get_mut(id.block)?
            .storage
            .get_mut(id.offset..id.offset.checked_add(id.len)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_8192_original_unmodified_c_pool_layouts() {
        let rows = include_str!("../tests/fixtures/palloc_small.tsv");
        assert_eq!(rows.lines().count(), 8192);
        for (case, line) in rows.lines().enumerate() {
            let fields: Vec<&str> = line.split('\t').collect();
            assert_eq!(fields.len(), 7, "columns {case}");
            let pool_size: usize = fields[0].parse().unwrap();
            let mut pool = NgxSmallPool::new(pool_size).unwrap();
            let expected_max: usize = fields[2].parse().unwrap();
            assert_eq!(pool.max_small(), expected_max, "max {case}");
            let mut returned = Vec::new();
            for part in fields[1].split(',') {
                let (mode, size) = part.split_once(':').unwrap();
                let size: usize = size.parse().unwrap();
                let slot = match mode {
                    "A" => pool.palloc(size),
                    "N" => pool.pnalloc(size),
                    _ => panic!("bad mode {case}"),
                }
                .unwrap();
                assert_eq!(pool.bytes(slot).unwrap().len(), size, "slice {case}");
                returned.push(format!("{}:{}", slot.block(), slot.offset()));
            }
            let expected_blocks: usize = fields[3].parse().unwrap();
            let expected_current: usize = fields[4].parse().unwrap();
            assert_eq!(pool.block_count(), expected_blocks, "blocks {case}");
            assert_eq!(pool.current_block(), expected_current, "current {case}");
            assert_eq!(returned.join(","), fields[5], "allocation slots {case}");
            let states = pool
                .block_states()
                .map(|(l, f)| format!("{l}:{f}"))
                .collect::<Vec<_>>()
                .join(",");
            assert_eq!(states, fields[6], "linked block states {case}");
        }
    }

    #[test]
    fn rejects_invalid_sizes_and_excludes_large_allocation_path() {
        assert!(matches!(
            NgxSmallPool::new(111),
            Err(NgxSmallPoolError::InvalidPoolSize)
        ));
        let mut pool = NgxSmallPool::new(128).unwrap();
        assert_eq!(pool.max_small(), 48);
        assert_eq!(
            pool.palloc(49),
            Err(NgxSmallPoolError::NeedsLargeAllocation)
        );
        assert_eq!(pool.block_count(), 1);
        assert_eq!(pool.current_block(), 0);
    }

    #[test]
    fn allocated_bytes_remain_addressable_after_new_blocks() {
        let mut pool = NgxSmallPool::new(128).unwrap();
        let a = pool.pnalloc(32).unwrap();
        pool.bytes_mut(a).unwrap().copy_from_slice(&[0x3b; 32]);
        let b = pool.palloc(40).unwrap();
        pool.bytes_mut(b).unwrap().copy_from_slice(&[0x5a; 40]);
        assert_eq!(pool.block_count(), 2);
        assert_eq!(pool.bytes(a).unwrap(), &[0x3b; 32]);
        assert_eq!(pool.bytes(b).unwrap(), &[0x5a; 40]);
    }

    #[test]
    fn zero_length_matches_c_offset_side_effects() {
        let mut pool = NgxSmallPool::new(128).unwrap();
        let a = pool.pnalloc(1).unwrap();
        assert_eq!(a.offset(), 80);
        let z = pool.palloc(0).unwrap();
        assert_eq!(z.offset(), 88);
        assert!(pool.bytes(z).unwrap().is_empty());
        assert_eq!(pool.block_states().next(), Some((88, 0)));
    }

    #[test]
    fn foreign_small_handle_cannot_access_another_pool_at_identical_offset() {
        let mut a = NgxSmallPool::new(128).unwrap();
        let mut b = NgxSmallPool::new(128).unwrap();
        let first = a.palloc(16).unwrap();
        let second = b.palloc(16).unwrap();
        assert_eq!(
            (first.block(), first.offset()),
            (second.block(), second.offset())
        );
        assert_ne!(first, second);
        b.bytes_mut(second).unwrap().fill(0x5a);
        assert!(b.bytes(first).is_none());
        assert!(b.bytes_mut(first).is_none());
        assert_eq!(b.bytes(second).unwrap(), &[0x5a; 16]);

        // Even when both pools have identical reset epochs and allocation
        // offsets, identities are still distinct.
        a.reset();
        b.reset();
        let after_a = a.palloc(16).unwrap();
        let after_b = b.palloc(16).unwrap();
        assert_ne!(after_a, after_b);
        assert!(b.bytes(after_a).is_none());
        assert!(a.bytes(after_b).is_none());
    }

    #[test]
    fn every_small_block_is_physically_aligned_before_and_after_reset() {
        for size in [112, 128, 129, 256, 1024, 4096] {
            let mut pool = NgxSmallPool::new(size).unwrap();
            let initial_address = pool.blocks[0].storage.as_ptr() as usize;
            assert_eq!(initial_address % POOL_ALIGNMENT, 0, "first block {size}");

            // Exercise both allocation paths, including secondary blocks.
            for index in 0..(size / 8 + 20) {
                let aligned = index % 3 != 0;
                let id = if aligned {
                    pool.palloc(16).unwrap()
                } else {
                    pool.pnalloc(1).unwrap()
                };
                let bytes = pool.bytes(id).unwrap();
                if aligned {
                    assert_eq!(
                        bytes.as_ptr() as usize % WORD_ALIGN,
                        0,
                        "request {index} size {size}"
                    );
                }
                pool.bytes_mut(id).unwrap().fill((index % 251) as u8);
            }
            assert!(pool.block_count() > 1, "secondary blocks size {size}");
            for block in &pool.blocks {
                assert_eq!(
                    block.storage.as_ptr() as usize % POOL_ALIGNMENT,
                    0,
                    "block size {size}"
                );
                assert_eq!(block.storage.len(), size, "logical backing length {size}");
            }
            assert_eq!(pool.blocks[0].storage.as_ptr() as usize, initial_address);

            pool.reset();
            assert_eq!(pool.blocks[0].storage.as_ptr() as usize, initial_address);
            for block in &pool.blocks {
                assert_eq!(block.storage.as_ptr() as usize % POOL_ALIGNMENT, 0);
            }
            let after = pool.palloc(16).unwrap();
            assert_eq!(pool.bytes(after).unwrap().as_ptr() as usize % WORD_ALIGN, 0);
        }
    }

    #[test]
    fn aligned_block_storage_exposes_no_rounded_padding() {
        for len in [112, 113, 127, 129, 255, 4097] {
            let mut storage = AlignedBlockStorage::new(len).unwrap();
            assert_eq!(storage.len(), len);
            assert_eq!(storage.as_ptr() as usize % POOL_ALIGNMENT, 0);
            assert!(storage.words.len() * POOL_ALIGNMENT >= len);
            assert!(storage.words.len() * POOL_ALIGNMENT - len < POOL_ALIGNMENT);
            storage.fill(0xa5);
            assert!(storage.iter().all(|&b| b == 0xa5));
        }
    }
}
