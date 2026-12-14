# NGINX → Rust module porting register

Original NGINX C sources remain untouched. A module is **differentially tested**
when Rust output matches the original C implementation on documented fixtures;
that alone does not establish full behavioral equivalence or production readiness.

| NGINX source | Rust location | Status | Reference | Evidence |
| --- | --- | --- | --- | --- |
| `src/event/*` (partial conceptual replacement) | `rust/crates/nginx-runtime` | Runtime bootstrapped (not an event-layer port) | `08d7bbf94` | Tokio task/timer smoke test |
| `src/core/ngx_array.c` and inline `ngx_array_init` | `nginx-core/src/ngx_array.rs` | Differential tests pass | `a50f33b` | 4,096 C traces × create/init/push/push_n/destroy with interleaved `ngx_palloc` and numbered native allocation failures; element storage location, nelts/nalloc, element contents after relocation, pool block/large states, native call counts; Linux x86_64/glibc. `push` with `nalloc == 0` and `n * size` overflow are outside the C contract (NRS-040/041) |
| `src/core/ngx_list.c` and inline `ngx_list_init` | `nginx-core/src/ngx_list.rs` | Differential tests pass | `2c37619` | 4,096 C traces × create/init/push with interleaved `ngx_palloc` and numbered native allocation failures; part header/element locations, part fill, element contents in list order, pool block/large states, native call counts; Linux x86_64/glibc. Push with `nalloc == 0` and `n * size` overflow are outside the C contract (NRS-042) |
| `src/core/ngx_queue.c` and `ngx_queue.h` macros | `nginx-core/src/ngx_queue.rs` | Differential tests pass | `b057a16` | 4,096 C traces × init/insert_head/insert_tail/remove/split/add/empty/middle/sort on node arenas (up to 16 elements, duplicate keys); outputs, comparator call counts and every node's final links; 699 sorts with ≥10 comparisons; default build (`NGX_DEBUG` off) |
| `src/core/ngx_rbtree.c` and `ngx_rbtree.h` | `nginx-core/src/ngx_rbtree.rs` | Differential tests pass | `8afd9b2` | 4,096 C traces (2,747 `ngx_rbtree_insert_value`, 1,349 `ngx_rbtree_insert_timer_value` with keys around the 2^64 wrap) × insert/delete/next/min on node arenas of up to 48 nodes, ~111k deletes; outputs, root and every field of every node including the sentinel; 100% line / 85 of 86 branch coverage of `ngx_rbtree.c` (missed branch unreachable); Linux x86_64 |
| `src/core/ngx_hash.c` (keys: `ngx_hash_key`, `ngx_hash_key_lc`, `ngx_hash_strlow`) | `nginx-core/src/ngx_hash.rs` | Differential tests pass (partial module) | `68fe5b6` | 8,192 C vectors × value and lowered bytes; Linux x86_64 |
| `src/core/ngx_hash.c` (exact hash: `ngx_hash_init`, `ngx_hash_find`) | `nginx-core/src/ngx_hash.rs` | Differential tests pass (partial module) | `68fe5b6` | 4,096 C builds on the unmodified pool with numbered native allocation failures × result, log messages, size, allocations, full bucket walks, lookups, pool states, native calls; see [`HASH_PORT_AUDIT.md`](HASH_PORT_AUDIT.md); Linux x86_64, cacheline 64 |
| `src/core/ngx_hash.c` (wildcard: `ngx_hash_wildcard_init`, `ngx_hash_find_wc_head`, `ngx_hash_find_wc_tail`, `ngx_hash_find_combined`) | `nginx-core/src/ngx_hash.rs` | Differential tests pass (partial module) | `ccdca9a` | 4,096 C builds of exact + leading + trailing server-name hashes (shared or split pools, numbered native allocation failures) × results, log messages, recursive dumps of every nested hash (14,631 nested, all four tags), ~33k lookups through all three finders, pool states, native calls; Linux x86_64, cacheline 64 |
| `src/core/ngx_murmurhash.c` | `nginx-core/src/ngx_murmurhash.rs` | Differential tests pass | `828731890` | 66 C vectors |
| `src/core/ngx_crc32.c` and `ngx_crc32.h` | `nginx-core/src/ngx_crc32.rs` | Differential tests pass | `db68069ec` | 556 C vectors |
| `src/core/ngx_parse.c` | `nginx-core/src/ngx_parse.rs` | Differential tests pass | `37dc6524d` | 3,670 C vectors × 4 outputs; Linux x86_64 |
| `src/core/ngx_parse_time.c` (`ngx_parse_http_time`) | `nginx-core/src/ngx_parse_http_time.rs` | Differential tests pass | `4604c5bc1` | 4,014 C vectors; Linux x86_64, 64-bit time_t |
| `src/core/ngx_string.c` (numeric subset: 6 functions) | `nginx-core/src/ngx_string_numeric.rs` | Differential tests pass (module complete) | ee275918c | 5,224 C vectors × 6 functions; Linux x86_64 |
| `src/core/ngx_string.c` (byte-string subset: 7 functions) | `nginx-core/src/ngx_string_basic.rs` | Differential tests pass (module complete) | `d5cb0a106` | 6,536 C vectors × 7 functions; Linux x86_64/glibc |
| `src/core/ngx_string.c` (substring-search subset: 4 functions) | `nginx-core/src/ngx_string_search.rs` | Differential tests pass (module complete) | `79972304f` | 8,069 C vectors × 4 functions; Linux x86_64 |
| `src/core/ngx_string.c` (hex/Base64 subset: 5 public functions) | `nginx-core/src/ngx_string_base64.rs` | Differential tests pass (module complete) | `f4bf0375b` | 11,792 C vectors × 5 functions; Linux x86_64 |
| `src/core/ngx_string.c` (UTF-8 subset: 3 functions) | `nginx-core/src/ngx_string_utf8.rs` | Differential tests pass (module complete) | `96c0d1365` | 7,386 C vectors × 3 functions; Linux x86_64 |
| `src/core/ngx_string.c` (`ngx_escape_uri`: 8 modes) | `nginx-core/src/ngx_string_escape_uri.rs` | Differential tests pass (module complete) | `ae68ccbaf` | 8,192 C vectors × count and escaped bytes; Linux x86_64 |

| `src/core/ngx_string.c` (`ngx_unescape_uri`: flags, pointer advances) | `nginx-core/src/ngx_string_unescape_uri.rs` | Differential tests pass (module complete) | `b51e128a0` | 16,384 C vectors × output/consumed/written; Linux x86_64 |

| `src/core/ngx_string.c` (`ngx_escape_html`, `ngx_escape_json`) | `nginx-core/src/ngx_string_escape_html_json.rs` | Differential tests pass (module complete) | `1e0fe41ba` | 8,192 C vectors × extra length and bytes for both functions; Linux x86_64 |
| `src/core/ngx_string.c` (`ngx_cpystrn`, `ngx_dns_strcmp`, `ngx_filename_cmp`) | `nginx-core/src/ngx_string_copy_compare.rs` | Differential tests pass (module complete) | `371feebec` | 8,192 C vectors × copy buffer/offset, DNS order, filename modes 0/1; Linux x86_64/C locale |
| `src/core/ngx_string.c` (`ngx_sprintf_num`, `ngx_sprintf_str`: static formatting helpers) | `nginx-core/src/ngx_string_format_helpers.rs` | Differential tests pass (module complete) | `c03522ef3` | 8,192 C vectors × width/cap/mode/raw-byte-string; Linux x86_64 |
| `src/core/ngx_string.c` (`ngx_sprintf`, `ngx_snprintf`, `ngx_slprintf`, `ngx_vslprintf`) | `nginx-core/src/ngx_string_formatter.rs` | Differential tests pass (module complete) | `90e75d7f9` | 8,192 C vectors × 4 entrypoints; typed arguments, Linux x86_64 |

| `src/core/ngx_string.c` (`ngx_sort`: stable insertion sort) | `nginx-core/src/ngx_string_sort.rs` | Differential tests pass (module complete) | `3550ac3b0` | 8,192 C vectors × output bytes/comparator calls; Linux x86_64 |
| `src/core/ngx_string.c` (`ngx_pstrdup`: pool allocation and exact byte copy) | `nginx-core/src/ngx_string_pstrdup.rs` | Differential tests pass (module complete) | `5c29ab1f3`, `523c4df` | 8,192 C vectors × size/request/failure/copy/guard with a stub `ngx_pnalloc`; plus 4,096 C traces of `ngx_pstrdup` on the unmodified pool (`ngx_pstrdup_in` on `NgxPool`) with numbered native allocation failures: 29,080 duplicates, small and large, contents, pool states, native call counts; Linux x86_64 |
| `src/core/ngx_string.c` (`ngx_str_rbtree_insert_value`, `ngx_str_rbtree_lookup`) | `nginx-core/src/ngx_string_rbtree.rs` | Differential tests pass (module complete) | `e7f9c0106`, `523c4df` | 8,192 C scenarios × `ngx_str_rbtree_insert_value` as a bare callback (unbalanced links/colors/lookups); plus 4,096 C traces of `ngx_rbtree_insert`/`ngx_rbtree_delete` with the string callback and `ngx_str_rbtree_lookup` on `NgxRbtree` (~75k deletes, key/length/memcmp ties, duplicates): outputs, root, every node field; Linux x86_64 |
| `src/core/ngx_string.c` (`ngx_explicit_memzero`: compiler-resistant wiping) | `nginx-core/src/ngx_string_explicit_memzero.rs` | Differential tests pass (module complete) | `acbb3d2de` | 8,192 C vectors × exact wiped region and unchanged surrounding bytes; optimized volatile IR |
| `src/core/ngx_palloc.c` (native allocation failures: `ngx_create_pool`, `ngx_palloc_block`, `ngx_palloc_large`, `ngx_pmemalign`, `ngx_pcalloc`, `ngx_pool_cleanup_add`) | `nginx-core/src/ngx_palloc_faults.rs`, `NgxAllocFaultPlan` in `ngx_palloc.rs` | Differential tests pass (module complete) | `c63657b` | 4,096 C traces × A/N/C/M/F/R with numbered `posix_memalign`/`malloc` failures (create, block, large buffer/record, aligned buffer/record) and 4,096 C traces × palloc/`cleanup_add` node and data failures; outputs, block/large states, native call counts; Linux x86_64/glibc |
| `src/core/ngx_palloc.c` (cross-pool safe-handle identity audit) | `nginx-core/src/ngx_palloc.rs`, `ngx_palloc_large.rs`, `ngx_palloc_cleanup.rs` | Rust ownership regression (partial module) | Pending | Small, large, aligned and cleanup handles reject identifiers from another pool even with identical indices/epochs; C fixtures unchanged and raw pointer ABI not claimed |
| `src/core/ngx_palloc.c` (`ngx_pool_cleanup_add`, `ngx_pool_run_cleanup_file`, `ngx_pool_cleanup_file`, `ngx_pool_delete_file`) | `nginx-core/src/ngx_palloc_cleanup.rs` | Differential tests pass (module complete) | This commit | 8,192 C traces × 24-byte cleanup metadata, LIFO dispatch, one-shot close, simulated unlink/close errors; OS calls, C callback ABI and reset-after-registration pending |
| `src/core/ngx_palloc.c` (`ngx_reset_pool`, `ngx_destroy_pool`: lifecycle without registered cleanup) | `nginx-core/src/ngx_palloc_lifecycle.rs`, `ngx_palloc.rs`, `ngx_palloc_large.rs` | Differential tests pass (module complete) | `55748a5e9` | 8,192 original C mixed allocations/reset/destroy traces × block cursors, free counts, record reuse and stale-handle revocation; cleanup handlers pending |
| `src/core/ngx_palloc.c` (`ngx_pmemalign`: physical alignment + fresh large record) | `nginx-core/src/ngx_palloc_large.rs` | Differential tests pass (module complete) | `5fc05e131` | 8,192 C vectors × mixed ordinary/aligned allocations, POSIX alignment, metadata order, invalid alignment and free; lifecycle/ABI pending |
| `src/core/ngx_palloc.c` (large: `ngx_palloc_large`, `ngx_pfree`, `ngx_pcalloc`) | `nginx-core/src/ngx_palloc_large.rs` | Differential tests pass (module complete) | `3c69b2183` | 8,192 original C sequences × record reuse, small metadata, free status, calloc; raw pointer ABI, alignment, failure injection, reset/cleanup pending |
| `src/core/ngx_palloc.c` (small pool: `ngx_create_pool`, `ngx_palloc`, `ngx_pnalloc`, `ngx_palloc_small`, `ngx_palloc_block`) | `nginx-core/src/ngx_palloc.rs` | Differential tests pass (module complete) | `323563e70` | 8,192 unmodified C allocation sequences × offsets, aligned/unaligned paths, block/current/failed states; large/lifecycle/cleanup pending |
| `src/core/ngx_string.c` (`ngx_memcpy`: conditional function/macro and diagnostic hook) | `nginx-core/src/ngx_string_memcpy.rs` | Differential tests pass (module complete) | `fbfde4b53` | 8,192 C vectors × 5 limit modes (0/1/8/32/64); C macro void return vs function pointer; diagnostic hook |

For `ngx_memn2cmp()`, differential tests compare the **sign** of the
result. The C `memcmp()` contract does not guarantee its magnitude.
Other results in the byte-string fixture remain exact comparisons.

On Linux x86_64 with signed `char`, `ngx_strcasestrn()` cannot match a
needle whose first byte is >= `0x80` due to C integer promotion.
The Rust port preserves this in the differential compatibility API.

## Stage 2 — core module inventory

Unit of progress: one original `src/core/*.c` translation unit.
This inventory is pinned to original sources at `ae68ccbaf`.
**10/43 completed**, **1/43 partial**, **32/43 not started**.
Partial function groups inside one C file do not count as completed
modules. Completion here means the current differential porting gate
passed, not that the Rust NGINX server is production-ready.

| Original C module | Status | Reference |
| --- | --- | --- |
| `src/core/nginx.c` | Not started | — |
| `src/core/ngx_array.c` | Complete (differential) | `a50f33b` |
| `src/core/ngx_bpf.c` | Not started | — |
| `src/core/ngx_buf.c` | Not started | — |
| `src/core/ngx_conf_file.c` | Not started | — |
| `src/core/ngx_connection.c` | Not started | — |
| `src/core/ngx_cpuinfo.c` | Not started | — |
| `src/core/ngx_crc32.c` | Complete (differential) | `db68069ec` |
| `src/core/ngx_crypt.c` | Not started | — |
| `src/core/ngx_cycle.c` | Not started | — |
| `src/core/ngx_data.c` | Not started | — |
| `src/core/ngx_file.c` | Not started | — |
| `src/core/ngx_hash.c` | Partial (keys, exact and wildcard hashes; key builder pending) | `68fe5b6`; [`HASH_PORT_AUDIT.md`](HASH_PORT_AUDIT.md) |
| `src/core/ngx_inet.c` | Not started | — |
| `src/core/ngx_json.c` | Not started | — |
| `src/core/ngx_json_parse.c` | Not started | — |
| `src/core/ngx_json_unescape.c` | Not started | — |
| `src/core/ngx_list.c` | Complete (differential) | `2c37619` |
| `src/core/ngx_log.c` | Not started | — |
| `src/core/ngx_md5.c` | Not started | — |
| `src/core/ngx_module.c` | Not started | — |
| `src/core/ngx_murmurhash.c` | Complete (differential) | `828731890` |
| `src/core/ngx_open_file_cache.c` | Not started | — |
| `src/core/ngx_output_chain.c` | Not started | — |
| `src/core/ngx_palloc.c` | Complete (differential) | `c63657b`; scope and exclusions in [`PALLOC_PORT_AUDIT.md`](PALLOC_PORT_AUDIT.md) |
| `src/core/ngx_parse.c` | Complete (differential) | `37dc6524d` |
| `src/core/ngx_parse_time.c` | Complete (differential) | `4604c5bc1` |
| `src/core/ngx_proxy_protocol.c` | Not started | — |
| `src/core/ngx_queue.c` | Complete (differential) | `b057a16` |
| `src/core/ngx_radix_tree.c` | Not started | — |
| `src/core/ngx_rbtree.c` | Complete (differential) | `8afd9b2` |
| `src/core/ngx_regex.c` | Not started | — |
| `src/core/ngx_resolver.c` | Not started | — |
| `src/core/ngx_rwlock.c` | Not started | — |
| `src/core/ngx_sha1.c` | Not started | — |
| `src/core/ngx_shmtx.c` | Not started | — |
| `src/core/ngx_siphash.c` | Not started | — |
| `src/core/ngx_slab.c` | Not started | — |
| `src/core/ngx_spinlock.c` | Not started | — |
| `src/core/ngx_string.c` | Complete (differential) | `523c4df`; scope and exclusions in [`STRING_MODULE_INTEGRATION_AUDIT.md`](STRING_MODULE_INTEGRATION_AUDIT.md) |
| `src/core/ngx_syslog.c` | Not started | — |
| `src/core/ngx_thread_pool.c` | Not started | — |
| `src/core/ngx_times.c` | Not started | — |

Function-level coverage for `ngx_string.c`: [`STRING_PORT_AUDIT.md`](STRING_PORT_AUDIT.md) (pinned to `1e0fe41ba`).

## Porting gate

1. Identify functions, platform widths, macros, types, and dependencies.
2. Build C-reference fixtures from the exact fork revision and commit a
   verifier in `rust/reference/` that recomputes every fixture value with
   the unmodified C code (see `rust/reference/README.md`).
3. Implement Rust behavior without modifying original C sources.
4. Run differential tests, workspace regression tests and
   `rust/reference/verify.sh` (also under ASan/UBSan).
5. Review scope and diff; commit/push only after explicit verification.

## C reference verification

All 36 fixtures are verified against the unmodified C sources by
`rust/reference/verify.sh` (CI job `c-reference`, plain and ASan/UBSan):
1,374,492 value checks over 235,729 fixture lines, Linux x86_64/glibc,
gcc and clang. The generators of the first 25 fixtures were not committed
and their random inputs cannot be regenerated byte for byte; the verifiers
instead prove that each stored output equals the C output for its stored
input. `palloc_faults`, `palloc_cleanup_faults`, `array`, `list`, `queue`,
`rbtree`, `string_rbtree_balanced`, `string_pstrdup_pool`, `hash_key`,
`hash` and `hash_wildcard` carry their
fixed-seed generators (`rust/reference/verify.sh --generate <name>`).
Inputs outside the C contract are guarded, not passed to C, and documented
in each verifier (`string_search`: `ngx_strlcasestrn` bounds; `string_utf8`:
`ngx_utf8_decode` with `n == 0`).

`ngx_parse.c` includes 64-bit Linux-specific reference limits for this stage.
Its `ngx_atosz` and `ngx_atoof` C implementations are extracted unchanged
from the pinned `src/core/ngx_string.c` for the reference harness.

## Physical small-block alignment (integration checkpoint)

- The Rust small-block backing uses owned 16-byte-aligned u128 storage,
  verified at compile time on the pinned target and by physical-pointer
  tests. Original C allocator layout/operation fixture data is unchanged.
- This is **not** C pointer ABI compatibility: the C pool headers are still
  modeled as byte offsets. `ngx_palloc.c` is Complete (differential) with
  native ABI, real OS file operations and `NGX_DEBUG_PALLOC` builds excluded
  (see `PALLOC_PORT_AUDIT.md`).
