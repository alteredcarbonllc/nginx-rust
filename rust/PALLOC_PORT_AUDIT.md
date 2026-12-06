# ngx_palloc.c — allocation contract and dependency preflight

**Source checkpoint:** `5f8ac3f86`, `feat/tokio-runtime` (2026-12-06).
**Status:** C reference established; Rust pool implementation **not yet started**.
**Scope:** original `src/core/ngx_palloc.c` and `ngx_palloc.h` unchanged.

## Tested original C small-allocation behavior

- Extracted unchanged original definitions of `ngx_create_pool`, `ngx_palloc`,
  `ngx_pnalloc`, `ngx_palloc_small`, and `ngx_palloc_block`; C glue supplies
  POSIX aligned allocation and a fail-fast *stub* for the out-of-scope
  `ngx_palloc_large` path.
- Compiled on Linux x86_64 with `-O2 -Wall -Wextra -Werror`.
- Verified 8,192 seeded request sequences against an independent Python
  model of offsets, linked-block allocation, `current`, per-block `failed`
  counters, allocation alignment and maximum small allocation size.
- Test ABI: `sizeof(ngx_pool_t)=80`, `sizeof(ngx_pool_data_t)=32`,
  `NGX_ALIGNMENT=8`, `NGX_POOL_ALIGNMENT=16`, page size model 4096,
  `NGX_DEBUG_PALLOC=0`.
- First block begins at offset 80; a subsequent block's first allocation
  begins at offset 32. `ngx_palloc()` aligns small allocations to 8 bytes;
  `ngx_pnalloc()` does not.
- This is a behavioral baseline for **small** allocations, not proof of
  allocator equivalence or safe lifetime/ownership integration.

## Remaining allocator surfaces

- Large allocations: `ngx_palloc_large`, `ngx_pmemalign`, `ngx_pfree`;
  `ngx_pool_large_t` tracking, limits, bookkeeping reuse and failures.
- Pool lifecycle: `ngx_reset_pool`, `ngx_destroy_pool`, cleanup handlers,
  cleanup file and delete file operations; OS/logging dependencies.
- `ngx_pcalloc`, `ngx_pool_cleanup_add`, `ngx_pool_run_cleanup_file`.
- Conditional `NGX_DEBUG_PALLOC`, `NGX_DEBUG`, alignment, page size,
  32/64-bit type layouts and abnormal/zero-size or undersized pool inputs.
- `ngx_palloc.c` depends on logging, file cleanup, block/free primitives,
  and in the wider core on `ngx_chain_t` and pool-owning callers.

## Rust integration boundary

`ngx_string_pstrdup.rs` currently uses `NgxBytePool` to borrow a destination
buffer. A future pool implementation must keep allocations alive through
pool destruction/reset and preserve the behavior needed by multiple active
allocations, rather than exposing references invalidated by vector growth.

**Decision:** Do not change the `4/43` core-module count, do not mark
`ngx_palloc.c` as Complete, and keep `ngx_string.c` integration Partial.
Next: port `ngx_create_pool` and small aligned/unaligned allocation into a
safe Rust allocator with differential tests against this baseline; then
handle large allocation and cleanup/lifecycle as separate phases.
