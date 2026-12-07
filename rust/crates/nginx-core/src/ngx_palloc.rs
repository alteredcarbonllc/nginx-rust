//! Small-block allocation *layout* adapter for NGINX `ngx_palloc.c`.
//!
//! The original C stores blocks in 16-byte-aligned native allocations,
//! holding raw pointers into them. This safe Rust adapter retains byte buffers
//! and describes allocations as (block index, byte offset, length) handles.
//! The offsets follow the original C ABI on the fixture's Linux x86_64 build;
//! the *physical pointers* of `Box<[u8]>` are NOT guaranteed 16-byte aligned.
//! This is not a drop-in raw-pointer/ABI replacement. In particular, the
//! large-allocation path and debug PALLOC are pending; reset is modeled without cleanup.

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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NgxSmallPoolError {
    InvalidPoolSize,
    NeedsLargeAllocation,
    OutOfMemory,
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

struct Block {
    storage: Box<[u8]>,
    last: usize,
    failed: usize,
}

impl Block {
    fn new(size: usize, last: usize) -> Result<Self, NgxSmallPoolError> {
        let mut bytes = Vec::new();
        bytes
            .try_reserve_exact(size)
            .map_err(|_| NgxSmallPoolError::OutOfMemory)?;
        bytes.resize(size, 0);
        Ok(Self {
            storage: bytes.into_boxed_slice(),
            last,
            failed: 0,
        })
    }
}

/// Memory-safe model of the original small-block fast path.
///
/// Allocation handles remain meaningful while this pool exists. Access to
/// their bytes requires borrowing the pool; a caller cannot retain a mutable
/// allocation slice while allocating new blocks. Reset/destroy are not yet
/// exposed. Thus aliases and pointer lifetimes are safer but not C-ABI equal.
pub struct NgxSmallPool {
    pool_id: u64,
    pool_size: usize,
    max: usize,
    current: usize,
    epoch: usize,
    blocks: Vec<Block>,
}

impl NgxSmallPool {
    /// Model `ngx_create_pool` for the verified 64-bit, 4096-page configuration.
    pub fn new(pool_size: usize) -> Result<Self, NgxSmallPoolError> {
        if pool_size < MIN_POOL_SIZE {
            return Err(NgxSmallPoolError::InvalidPoolSize);
        }
        let first = Block::new(pool_size, FIRST_HEADER)?;
        Ok(Self {
            pool_id: fresh_pool_id(),
            pool_size,
            max: (pool_size - FIRST_HEADER).min(SMALL_MAX),
            current: 0,
            epoch: 1,
            blocks: vec![first],
        })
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
}
