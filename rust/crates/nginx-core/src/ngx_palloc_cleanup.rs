//! Behavioral cleanup-list adapter for NGINX `ngx_palloc.c` (Linux x86_64).
//!
//! This models `ngx_pool_cleanup_add`, cleanup ordering, `ngx_pool_run_cleanup_file`,
//! and close/delete-file callback *dispatch*.  File events use an injected
//! deterministic system-call model; no real files are closed or deleted here.
//! The real OS/logging integration and raw C function-pointer ABI are pending.
//!
//! Unlike the original C `ngx_reset_pool`, the safe wrapper refuses reset
//! after any cleanup registration.  C keeps cleanup pointers while reusing
//! their pool storage; silently modeling that could create dangling aliases.

use crate::ngx_palloc::{NgxAllocFaultPlan, NgxSmallPoolError};
use crate::ngx_palloc_large::{NgxPool, NgxPoolAllocation, NgxPoolDestroyStats};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NgxCleanupId {
    pool_id: u64,
    index: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NgxCleanupHandler {
    None,
    Marker(u32),
    FileClose(i32),
    FileDelete(i32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NgxCleanupEvent {
    Marker(u32),
    Close(i32),
    Delete(i32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NgxCleanupResetError {
    RegisteredCleanup,
}

#[derive(Debug, PartialEq, Eq)]
pub struct NgxCleanupReport {
    pub pool: NgxPoolDestroyStats,
    pub events: Vec<NgxCleanupEvent>,
    pub close_alerts: usize,
    pub delete_criticals: usize,
}

struct CleanupRecord {
    node: NgxPoolAllocation,
    data: Option<NgxPoolAllocation>,
    handler: NgxCleanupHandler,
}

/// Safe wrapper: no direct mutable access to the underlying pool is exposed.
/// Models cleanup metadata as 24-byte C `ngx_pool_cleanup_t` allocations.
/// Callbacks are typed events and do NOT make operating-system calls.
pub struct NgxCleanupPool {
    pool: NgxPool,
    cleanup: Vec<CleanupRecord>, // insertion order; C `pool->cleanup` is reverse
    events: Vec<NgxCleanupEvent>,
    alerts: usize,
    criticals: usize,
}

impl NgxCleanupPool {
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
            pool: NgxPool::with_fault_plan(pool_size, plan)?,
            cleanup: Vec::new(),
            events: Vec::new(),
            alerts: 0,
            criticals: 0,
        })
    }

    /// Native allocation calls made so far, creation included.
    pub fn native_allocation_calls(&self) -> u64 {
        self.pool.native_allocation_calls()
    }
    pub fn max_small(&self) -> usize {
        self.pool.max_small()
    }
    pub fn block_count(&self) -> usize {
        self.pool.block_count()
    }
    pub fn current_block(&self) -> usize {
        self.pool.current_block()
    }
    pub fn block_states(&self) -> impl Iterator<Item = (usize, usize)> + '_ {
        self.pool.block_states()
    }
    pub fn large_states(&self) -> impl Iterator<Item = bool> + '_ {
        self.pool.large_states()
    }
    pub fn handler_states(&self) -> impl Iterator<Item = NgxCleanupHandler> + '_ {
        self.cleanup.iter().map(|c| c.handler)
    }
    pub fn palloc(&mut self, size: usize) -> Result<NgxPoolAllocation, NgxSmallPoolError> {
        self.pool.palloc(size)
    }

    /// `ngx_pool_cleanup_add`: first allocates the 24-byte linked-list node,
    /// then the optional `data` buffer using the regular pool allocator.
    /// A failed data allocation may have consumed node space, like C.
    pub fn cleanup_add(&mut self, size: usize) -> Result<NgxCleanupId, NgxSmallPoolError> {
        let node = self.pool.palloc(24)?;
        let data = if size == 0 {
            None
        } else {
            Some(self.pool.palloc(size)?)
        };
        let id = NgxCleanupId {
            pool_id: self.pool.pool_id(),
            index: self.cleanup.len(),
        };
        self.cleanup.push(CleanupRecord {
            node,
            data,
            handler: NgxCleanupHandler::None,
        });
        Ok(id)
    }
    pub fn node_allocation(&self, id: NgxCleanupId) -> Option<NgxPoolAllocation> {
        if id.pool_id != self.pool.pool_id() {
            return None;
        }
        self.cleanup.get(id.index).map(|c| c.node)
    }
    pub fn data_allocation(&self, id: NgxCleanupId) -> Option<NgxPoolAllocation> {
        if id.pool_id != self.pool.pool_id() {
            return None;
        }
        self.cleanup.get(id.index).and_then(|c| c.data)
    }

    /// Typed handler selection stands in for assigning a C function pointer.
    /// A marker must have at least four bytes of its own allocated data.
    pub fn set_handler(&mut self, id: NgxCleanupId, handler: NgxCleanupHandler) -> bool {
        if id.pool_id != self.pool.pool_id() {
            return false;
        }
        let Some(record) = self.cleanup.get(id.index) else {
            return false;
        };
        if let NgxCleanupHandler::Marker(value) = handler {
            let Some(data) = record.data else {
                return false;
            };
            let Some(region) = self.pool.bytes_mut(data) else {
                return false;
            };
            if region.len() < 4 {
                return false;
            }
            region[..4].copy_from_slice(&value.to_ne_bytes());
        }
        self.cleanup[id.index].handler = handler;
        true
    }

    /// Allows reset only if no cleanup node has ever been registered.
    /// This deliberately excludes C's potentially dangling cleanup-list state.
    pub fn try_reset(&mut self) -> Result<(), NgxCleanupResetError> {
        if !self.cleanup.is_empty() {
            return Err(NgxCleanupResetError::RegisteredCleanup);
        }
        self.pool.reset();
        Ok(())
    }

    fn emit(&mut self, handler: NgxCleanupHandler) {
        match handler {
            NgxCleanupHandler::None => {}
            NgxCleanupHandler::Marker(id) => self.events.push(NgxCleanupEvent::Marker(id)),
            NgxCleanupHandler::FileClose(fd) => self.close(fd),
            NgxCleanupHandler::FileDelete(fd) => {
                self.events.push(NgxCleanupEvent::Delete(fd));
                // Stubbed unlink: ENOENT on multiples of 5 (ignored by NGINX),
                // EACCES on other multiples of 11 (logged as critical).
                if fd % 5 != 0 && fd % 11 == 0 {
                    self.criticals += 1;
                }
                self.close(fd);
            }
        }
    }
    fn close(&mut self, fd: i32) {
        self.events.push(NgxCleanupEvent::Close(fd));
        // Stubbed close: EIO on multiples of 7 (logged as alert).
        if fd % 7 == 0 {
            self.alerts += 1;
        }
    }

    /// The original searches from head and invokes only the FIRST matching
    /// `ngx_pool_cleanup_file` handler, then disables that callback.
    /// `ngx_pool_delete_file` does not match this early-close path.
    pub fn run_cleanup_file(&mut self, fd: i32) -> bool {
        let target = self
            .cleanup
            .iter()
            .rposition(|c| c.handler == NgxCleanupHandler::FileClose(fd));
        let Some(index) = target else {
            return false;
        };
        self.cleanup[index].handler = NgxCleanupHandler::None;
        self.emit(NgxCleanupHandler::FileClose(fd));
        true
    }

    /// Consumes the safe wrapper. Dispatches handlers in reverse insertion
    /// order BEFORE releasing underlying pool memory, matching C destroy.
    pub fn destroy(mut self) -> NgxCleanupReport {
        for index in (0..self.cleanup.len()).rev() {
            self.emit(self.cleanup[index].handler);
        }
        let pool = self.pool.destroy();
        NgxCleanupReport {
            pool,
            events: self.events,
            close_alerts: self.alerts,
            delete_criticals: self.criticals,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn render(slot: NgxPoolAllocation) -> String {
        match slot {
            NgxPoolAllocation::Small(s) => format!("S{}:{}", s.block(), s.offset()),
            NgxPoolAllocation::Large { slot, .. } => format!("L{slot}"),
        }
    }
    fn events_text(events: &[NgxCleanupEvent]) -> String {
        let parts = events
            .iter()
            .map(|e| match e {
                NgxCleanupEvent::Marker(i) => format!("K{i}"),
                NgxCleanupEvent::Close(i) => format!("C{i}"),
                NgxCleanupEvent::Delete(i) => format!("D{i}"),
            })
            .collect::<Vec<_>>();
        if parts.is_empty() {
            "-".to_string()
        } else {
            parts.join(",")
        }
    }

    #[test]
    fn matches_8192_unmodified_c_cleanup_traces() {
        let rows = include_str!("../tests/fixtures/palloc_cleanup.tsv");
        assert_eq!(rows.lines().count(), 8192);
        for (case, line) in rows.lines().enumerate() {
            let f: Vec<&str> = line.split('\t').collect();
            assert_eq!(f.len(), 13, "columns {case}");
            let pool_size: usize = f[0].parse().unwrap();
            let mut pool = NgxCleanupPool::new(pool_size).unwrap();
            let mut outputs = Vec::new();
            for token in f[1].split(',') {
                let parts: Vec<&str> = token.split(':').collect();
                let mode = parts[0];
                let result = match mode {
                    "K" | "N" | "O" | "D" => {
                        let size: usize = match mode {
                            "K" => parts[2].parse().unwrap(),
                            "N" => parts[1].parse().unwrap(),
                            _ => 24,
                        };
                        let id = pool.cleanup_add(size).unwrap();
                        let handler = match mode {
                            "K" => NgxCleanupHandler::Marker(parts[1].parse().unwrap()),
                            "O" => NgxCleanupHandler::FileClose(parts[1].parse().unwrap()),
                            "D" => NgxCleanupHandler::FileDelete(parts[1].parse().unwrap()),
                            _ => NgxCleanupHandler::None,
                        };
                        assert!(pool.set_handler(id, handler), "register {case}");
                        let node = render(pool.node_allocation(id).unwrap());
                        let data = pool
                            .data_allocation(id)
                            .map(render)
                            .unwrap_or_else(|| "-".to_string());
                        format!("{node}/{data}")
                    }
                    "P" => render(pool.palloc(parts[1].parse().unwrap()).unwrap()),
                    "R" => {
                        if pool.run_cleanup_file(parts[1].parse().unwrap()) {
                            "RUN".to_string()
                        } else {
                            "MISS".to_string()
                        }
                    }
                    _ => panic!("unexpected {token} on case {case}"),
                };
                outputs.push(result);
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
                .map(|(last, failed)| format!("{last}:{failed}"))
                .collect::<Vec<_>>()
                .join(",");
            assert_eq!(states, f[6], "block states {case}");
            let large = pool
                .large_states()
                .map(|active| if active { '1' } else { '0' })
                .collect::<String>();
            assert_eq!(
                if large.is_empty() { "-" } else { &large },
                f[7],
                "large {case}"
            );
            let handlers = pool
                .handler_states()
                .map(|h| match h {
                    NgxCleanupHandler::None => '0',
                    NgxCleanupHandler::Marker(_) => 'K',
                    NgxCleanupHandler::FileClose(_) => 'O',
                    NgxCleanupHandler::FileDelete(_) => 'D',
                })
                .collect::<String>();
            assert_eq!(
                if handlers.is_empty() { "-" } else { &handlers },
                f[8],
                "handler state {case}"
            );
            let result = pool.destroy();
            assert_eq!(events_text(&result.events), f[9], "callback order {case}");
            assert_eq!(
                result.close_alerts,
                f[10].parse().unwrap(),
                "close logs {case}"
            );
            assert_eq!(
                result.delete_criticals,
                f[11].parse().unwrap(),
                "delete logs {case}"
            );
            assert_eq!(
                result.pool.freed_blocks + result.pool.freed_large,
                f[12].parse().unwrap(),
                "frees {case}"
            );
        }
    }

    #[test]
    fn run_file_is_single_use_and_does_not_match_delete_file() {
        let mut p = NgxCleanupPool::new(128).unwrap();
        let first = p.cleanup_add(24).unwrap();
        let second = p.cleanup_add(24).unwrap();
        let third = p.cleanup_add(24).unwrap();
        assert!(p.set_handler(first, NgxCleanupHandler::FileClose(7)));
        assert!(p.set_handler(second, NgxCleanupHandler::FileDelete(7)));
        assert!(p.set_handler(third, NgxCleanupHandler::FileClose(7)));
        assert!(p.run_cleanup_file(7));
        assert!(p.run_cleanup_file(7));
        assert!(!p.run_cleanup_file(7));
        let report = p.destroy();
        assert_eq!(events_text(&report.events), "C7,C7,D7,C7");
        assert_eq!(report.close_alerts, 3);
    }

    #[test]
    fn safe_wrapper_rejects_reset_after_registration() {
        let mut p = NgxCleanupPool::new(112).unwrap();
        assert_eq!(p.try_reset(), Ok(()));
        let id = p.cleanup_add(0).unwrap();
        assert_eq!(p.data_allocation(id), None);
        assert_eq!(p.try_reset(), Err(NgxCleanupResetError::RegisteredCleanup));
        assert!(!p.set_handler(id, NgxCleanupHandler::Marker(1)));
        assert!(p.set_handler(id, NgxCleanupHandler::None));
    }

    #[test]
    fn foreign_cleanup_registration_id_cannot_mutate_other_pool() {
        let mut a = NgxCleanupPool::new(128).unwrap();
        let mut b = NgxCleanupPool::new(128).unwrap();
        let first = a.cleanup_add(24).unwrap();
        let second = b.cleanup_add(24).unwrap();
        assert_ne!(first, second);
        assert!(b.node_allocation(first).is_none());
        assert!(b.data_allocation(first).is_none());
        assert!(!b.set_handler(first, NgxCleanupHandler::Marker(99)));
        assert!(b.set_handler(second, NgxCleanupHandler::Marker(7)));
        let result = b.destroy();
        assert_eq!(result.events, vec![NgxCleanupEvent::Marker(7)]);
    }
}
