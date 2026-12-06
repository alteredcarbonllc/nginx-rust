//! Safe *behavioral* adapter for NGINX pool large allocations and `ngx_pfree`.
//!
//! Retains the small-pool layout adapter; for sizes above `max`, the original
//! C allocates a separate region and tracks it through `ngx_pool_large_t`
//! records allocated within the small pool. Reused empty records are scanned
//! from the newest, up to five nodes. This Rust adapter models the metadata
//! and borrow/lifetime rules without claiming C pointer/ABI equivalence.
//! Allocations contain initialized bytes (unlike uninitialized C malloc).
//! Actual pointer alignment, injected OOM, destroy/reset, and cleanup are
//! separate integration work. Stable handles include a generation, so stale
//! large allocation handles are invalid after a record is reused.

use crate::ngx_palloc::{NgxSmallAllocation, NgxSmallPool, NgxSmallPoolError};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NgxPoolAllocation {
    Small(NgxSmallAllocation),
    Large {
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

struct LargeRecord {
    bytes: Option<Box<[u8]>>,
    generation: usize,
}

pub struct NgxPool {
    small: NgxSmallPool,
    large: Vec<LargeRecord>,
}

impl NgxPool {
    pub fn new(pool_size: usize) -> Result<Self, NgxSmallPoolError> {
        Ok(Self {
            small: NgxSmallPool::new(pool_size)?,
            large: Vec::new(),
        })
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
        self.large.iter().map(|r| r.bytes.is_some())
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
            let mut buffer = Vec::new();
            buffer
                .try_reserve_exact(size)
                .map_err(|_| NgxSmallPoolError::OutOfMemory)?;
            buffer.resize(size, 0);
            let bytes = buffer.into_boxed_slice();
            let slot = if let Some(index) = (0..self.large.len())
                .rev()
                .take(5)
                .find(|&index| self.large[index].bytes.is_none())
            {
                self.large[index].generation = self.large[index].generation.wrapping_add(1);
                self.large[index].bytes = Some(bytes);
                index
            } else {
                // `ngx_palloc_large` allocates ngx_pool_large_t (16-byte C
                // layout) via the *aligned small* allocation path.
                self.small.palloc(16)?;
                let index = self.large.len();
                self.large.push(LargeRecord {
                    bytes: Some(bytes),
                    generation: 1,
                });
                index
            };
            NgxPoolAllocation::Large {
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

    pub fn pfree(&mut self, allocation: NgxPoolAllocation) -> NgxFreeResult {
        let NgxPoolAllocation::Large {
            slot, generation, ..
        } = allocation
        else {
            return NgxFreeResult::Declined;
        };
        let Some(record) = self.large.get_mut(slot) else {
            return NgxFreeResult::Declined;
        };
        if record.generation != generation || record.bytes.is_none() {
            return NgxFreeResult::Declined;
        }
        record.bytes = None;
        NgxFreeResult::Freed
    }

    pub fn bytes(&self, allocation: NgxPoolAllocation) -> Option<&[u8]> {
        match allocation {
            NgxPoolAllocation::Small(id) => self.small.bytes(id),
            NgxPoolAllocation::Large {
                slot,
                generation,
                len,
            } => {
                let record = self.large.get(slot)?;
                if record.generation != generation {
                    return None;
                }
                let b = record.bytes.as_deref()?;
                b.get(..len)
            }
        }
    }
    pub fn bytes_mut(&mut self, allocation: NgxPoolAllocation) -> Option<&mut [u8]> {
        match allocation {
            NgxPoolAllocation::Small(id) => self.small.bytes_mut(id),
            NgxPoolAllocation::Large {
                slot,
                generation,
                len,
            } => {
                let record = self.large.get_mut(slot)?;
                if record.generation != generation {
                    return None;
                }
                record.bytes.as_deref_mut()?.get_mut(..len)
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
}
