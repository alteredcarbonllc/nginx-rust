# ngx_palloc.c — allocation contract and dependency preflight

**Source checkpoint:** `5f8ac3f86`, `feat/tokio-runtime` (2026-12-06).
**Status:** Complete (differential) since `c63657b` — every live function of `ngx_palloc.c` is ported and differentially tested, including native allocation failure branches. Native C ABI, real OS file operations and `NGX_DEBUG_PALLOC` builds are excluded; see "Completion scope" at the end. Earlier sections record the history and are not current status.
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

## Rust small-pool adapter (differential tests passed; integration pending)

- `nginx-core/src/ngx_palloc.rs` models the five extracted C entrypoints on
  Linux x86_64 (`NGX_DEBUG_PALLOC=0`), including exact offsets, block
  topology, alignment increments, `current` and `failed` heuristics.
- 8,192 original C allocation traces are preserved as
  `tests/fixtures/palloc_small.tsv` and asserted by Rust tests.
- Stable index/offset handles and independent owned byte buffers are used;
  physical pointer alignment, byte-level uninitialized memory, pointer aliasing
  and C ABI layout **are not** yet faithfully represented.
- The allocator returns `NeedsLargeAllocation` when the C code would use
  the not-yet-ported large allocation path; it is not a C-style NULL.
- Do not mark `ngx_palloc.c` Complete. Large, cleanup, lifecycle,
  platform configuration, and real `ngx_pstrdup` integration are pending.

## Mixed small/large allocation, free, and calloc (differential tests passed; integration pending)

- Extracts 8 unchanged C definitions (`ngx_create_pool`, `ngx_palloc`,
  `ngx_pnalloc`, `ngx_palloc_small`, `ngx_palloc_block`, `ngx_palloc_large`,
  `ngx_pfree`, `ngx_pcalloc`) and checks 8,192 mixed operation traces against
  an independent allocation/record-reuse state model.
- C `ngx_pool_large_t` metadata records take 16 bytes of small-pool space;
  the allocator probes only the newest five records for reuse of empty slots.
- `ngx_pcalloc` zeroes small and large byte ranges; `ngx_pfree` returns
  `NGX_DECLINED` for small pointers, frees tracked large pointers.
- Rust uses generation-bound handles, not raw pointer equality. It rejects
  stale handles after reuse; zero-initialized backing allocation buffers
  are not a byte-for-byte model of uninitialized C malloc.
- Not yet covered: `ngx_pmemalign`, reset/destroy, cleanup callbacks,
  `NGX_DEBUG_PALLOC`, injected allocation failures, physical pointer alignment
  and integration with pool-borrowed `ngx_pstrdup`.

## Aligned physical memory allocation (differential tests passed; integration pending)

- `ngx_pmemalign` is extracted as the ninth original NGINX C definition in
  this differential reference harness. 8,192 mixed ordinary/aligned/free
  traces check pool metadata, error returns and actual POSIX pointer alignment.
- Unlike `ngx_palloc_large`, the original C aligned allocator **always**
  allocates a new `ngx_pool_large_t` entry; a free record is not reused by
  `ngx_pmemalign`. Subsequent ordinary large allocations may reuse freed
  records within their bounded five-entry search.
- Rust uses `std::alloc` with a positive-size `Layout` even for a requested
  zero-length allocation, aligns the real pointer and retains the exact
  layout for `dealloc`. All bytes are initialized before safe slice access.
- Invalid POSIX alignments (< pointer width, non-power-of-two) are rejected
  without modifying pool state. This is a behavioral model of the
  `NGX_HAVE_POSIX_MEMALIGN` branch on Linux x86_64.
- Physical alignment of the original *small* `Box<[u8]>` blocks, 32-bit
  platforms, OOM fault injection, cross-allocator pointer ABI, reset/destroy
  and cleanup remain separate integration work. The core count stays 4/43.

## Pool reset and destroy (differential tests passed; cleanup integration pending)

- Exact original C `ngx_reset_pool` and `ngx_destroy_pool` bodies are extracted
  with the existing 9 allocation definitions. 8,192 seeded mixed C traces
  match an independent Python state/free-count model; Rust fixtures replay
  the same requests and validate results on the pinned x86_64 ABI.
- On reset C frees all live large allocations and detaches large records,
  retains the linked small blocks, resets `current` and all `failed` counters,
  and sets **every** block's `last` to `sizeof(ngx_pool_t)` (80), including
  secondary blocks whose first allocation originally started at 32.
- Rust invalidates prior small allocations with a pool epoch and prior large
  allocations with monotonically increasing generations, including slot
  reuse after reset. This is stronger safe-handle behavior than C raw pointers.
- `NgxPool::destroy(self)` consumes the pool and drops owned memory; the
  returned stats count released live large allocations and small blocks.
- This audit intentionally registers **no C cleanup handlers**. NGINX
  destruction runs cleanup callbacks before freeing memory, while reset does
  not run callbacks and leaves the cleanup list intact; the Rust cleanup
  registration/handler semantics remain a **blocking separate port**.
- The old Rust `Box<[u8]>` small-block physical alignment and cross-pool
  handle ownership/FFI contracts remain to be audited. No completion claim.

## Cleanup registration and callback dispatch (differential tests passed; OS integration pending)

- Four additional original C entrypoints are extracted unchanged, for 15
  total pool functions. 8,192 deterministic cleanup-registration and handler
  traces are compared with an independent Python state model and replayed by
  the Rust fixture test. The C harness replaces close/unlink with deterministic
  system-call stubs; **no real file operation is demonstrated**.
- `ngx_pool_cleanup_add` takes 24 bytes of ordinary aligned pool space for
  its node, and optional data from the same pool allocator. Nodes are linked
  newest-first; on destroy, active callbacks run before storage is freed.
- `ngx_pool_run_cleanup_file` searches from the head for the first matching
  close-only callback and nulls its handler after execution. A delete-file
  callback is not eligible for the early-close search. Delete/unlink errors
  ignore ENOENT; simulated close errors log alerts and other delete errors
  log criticals. Those are stubbed observable **events**, not real syscalls.
- `NgxCleanupPool` is a safe wrapper over `NgxPool`, with typed callbacks and
  no direct mutable access to the underlying pool. It deliberately rejects
  `try_reset()` after cleanup registration. The original C does not reject
  this sequence, but retains potentially stale cleanup pointers after reset.
- Still pending: real OS file handles, file paths, error propagation and log
  integration; arbitrary callbacks and C ABI; injected OOM, cross-pool identity,
  allocator failure/side-effect semantics, platform/debug variants and complete
  integration review. Keep `ngx_palloc.c` Partial and the core count at 4/43.

## Cross-pool handle identity (safe Rust adapter)

- The previous Rust handles were ambiguous between independently created pools:
  the first small allocation used the same block/offset/epoch, the first large
  allocation used the same slot/generation, and cleanup IDs were indices only.
  A foreign handle could address or release another pool's live allocation.
- Each `NgxSmallPool` now receives a process-local monotonically increasing
  `u64` identity, shared by its owning `NgxPool` and `NgxCleanupPool`. Small,
  large, aligned and cleanup handles bind to that identity, with rejecting
  access paths and regression tests for intentionally coincident layouts.
- The atomic identity allocator refuses counter wrap rather than reissuing an
  identity. This is typed Rust handle isolation, **not** C raw-pointer ABI
  compatibility, an unforgeable security token or a multi-process identifier.
- All prior C differential fixture expectations remain unchanged. FFI, physical
  small-block alignment, real file operations, injected OOM and platform modes
  are outstanding; do not mark `ngx_palloc.c` Complete.

## Physical small-block alignment (Rust owned backing; ABI still partial)

- `NgxSmallPool` owns `AlignedBlockStorage` backed by `Box<[u128]>`.
  A compile-time assertion requires `align_of::<u128>() >= 16` on the
  pinned Linux x86_64 target. The allocator reserves rounded-up u128 words,
  but exposes **exactly** the requested pool-byte extent, never padding.
- The initial block and every secondary block now have a physically aligned
  starting address; `ngx_palloc`'s aligned small handles point at addresses
  divisible by the pinned `NGX_ALIGNMENT` of 8. `ngx_pnalloc` remains
  intentionally unaligned after arbitrary preceding allocations.
- New tests check base addresses across growth, secondary blocks, reset,
  logical lengths, and initialized byte access; existing C differential
  offset fixtures remain byte-for-byte unchanged.
- Conversion of owned initialized u128 words to borrowed u8 slices uses two
  documented `unsafe` blocks, without manual allocation or deallocation.
  This does **not** model the in-memory C `ngx_pool_t`/`ngx_pool_data_t`
  fields or constitute a raw-pointer/FFI ABI replacement; fault injection,
  platform branches, cleanup OS integration and consumer integration remain.

## Native allocation failures (differential tests passed)

- `rust/reference/palloc_faults.c` and `palloc_cleanup_faults.c` run the
  unmodified `ngx_palloc.c` with `-Wl,--wrap=posix_memalign,--wrap=malloc`
  and number every native allocation the pool code makes, starting with
  `ngx_create_pool`. Calls in a fixed-seed fault set fail (ENOMEM / NULL).
  Each program is the fixture's generator (`--generate`) and its verifier.
- Branches covered: `ngx_create_pool` → NULL; `ngx_palloc_block` → NULL with
  block cursors and `failed` counters unchanged; `ngx_palloc_large` buffer
  failure, and record failure after a successful buffer (`ngx_free(p)`);
  `ngx_pmemalign` buffer and record failures, including invalid alignments,
  for which C still calls `posix_memalign()`; `ngx_pcalloc`;
  `ngx_pool_cleanup_add` node failure and data failure after the node was
  allocated (node space consumed, nothing linked).
- 4,096 A/N/C/M/F/R traces (2,257 with a NULL result, 130 failed creations)
  and 4,096 palloc/`cleanup_add` traces (1,704 with a NULL result) compare
  outputs, block and large states, cleanup node counts and native call
  counts. A mutation check (counting after the alignment check) fails both.
- Rust: `NgxAllocFaultPlan` and `with_fault_plan()` on `NgxSmallPool`,
  `NgxPool` and `NgxCleanupPool` number the same events. Rust-internal
  metadata growth (`Vec` pushes) is not a C allocation; it is neither
  numbered nor fallible and would abort on exhaustion.
- Generated traces free only allocations made since the last reset and
  never free one twice: in C a stale pointer can equal a newer `malloc()`
  result, which depends on the C allocator rather than on NGINX.

## Caller audit: reset with registered cleanups (NRS-035, NRS-036)

- In-tree callers of `ngx_reset_pool`: `ngx_http_geo_module.c` (2) and
  `ngx_stream_geo_module.c` (2), all on the per-directive `cf->pool` of the
  geo block parser. No path reachable from them calls
  `ngx_pool_cleanup_add` on that pool (`ngx_conf_parse` opens and closes
  include files itself). Reset after cleanup registration is therefore not
  used inside NGINX.
- `NgxCleanupPool::try_reset()` keeps rejecting that sequence. Safe Rust
  cannot reproduce C's dangling cleanup list over recycled memory; this is a
  documented divergence for out-of-tree callers, not a gap in the port.

## Completion scope

`ngx_palloc.c` counts as **Complete (differential)** under the porting
gate: all 15 live functions (`ngx_create_pool`, `ngx_destroy_pool`,
`ngx_reset_pool`, `ngx_palloc`, `ngx_pnalloc`, `ngx_palloc_small`,
`ngx_palloc_block`, `ngx_palloc_large`, `ngx_pmemalign`, `ngx_pfree`,
`ngx_pcalloc`, `ngx_pool_cleanup_add`, `ngx_pool_run_cleanup_file`,
`ngx_pool_cleanup_file`, `ngx_pool_delete_file`) are ported, and 7 fixtures
(49,152 traces) pass against the unmodified C on Linux x86_64/glibc,
default build options, page size 4096.

Explicitly **not** claimed, and tracked as integration work outside this
module:

- **Native C ABI / raw pointers.** Allocations are typed handles; no C
  caller can use the Rust pool yet. Same as every other completed module.
- **Real OS file operations.** `ngx_pool_cleanup_file` and
  `ngx_pool_delete_file` are ported as dispatch with deterministic
  close/unlink results and logging levels; real descriptors, paths and
  `ngx_log_t` integration belong to the OS/runtime layer.
- **`NGX_DEBUG_PALLOC`.** A manual developer define (not a configure
  option) that routes every `ngx_palloc`/`ngx_pnalloc` to the large path.
  Not modeled. `NGX_DEBUG` only adds debug logging.
- **Reset after cleanup registration** (see the caller audit above).
- `ngx_get_cached_block` is inside `#if 0` in the C source and is not
  compiled; it is intentionally not ported.
