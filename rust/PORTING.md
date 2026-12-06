# NGINX → Rust module porting register

Original NGINX C sources remain untouched. A module is **differentially tested**
when Rust output matches the original C implementation on documented fixtures;
that alone does not establish full behavioral equivalence or production readiness.

| NGINX source | Rust location | Status | Reference | Evidence |
| --- | --- | --- | --- | --- |
| `src/event/*` (partial conceptual replacement) | `rust/crates/nginx-runtime` | Runtime bootstrapped (not an event-layer port) | `08d7bbf94` | Tokio task/timer smoke test |
| `src/core/ngx_murmurhash.c` | `nginx-core/src/ngx_murmurhash.rs` | Differential tests pass | `828731890` | 66 C vectors |
| `src/core/ngx_crc32.c` and `ngx_crc32.h` | `nginx-core/src/ngx_crc32.rs` | Differential tests pass | `db68069ec` | 556 C vectors |
| `src/core/ngx_parse.c` | `nginx-core/src/ngx_parse.rs` | Differential tests pass | `37dc6524d` | 3,670 C vectors × 4 outputs; Linux x86_64 |
| `src/core/ngx_parse_time.c` (`ngx_parse_http_time`) | `nginx-core/src/ngx_parse_http_time.rs` | Differential tests pass | `4604c5bc1` | 4,014 C vectors; Linux x86_64, 64-bit time_t |
| `src/core/ngx_string.c` (numeric subset: 6 functions) | `nginx-core/src/ngx_string_numeric.rs` | Differential tests pass (partial module) | ee275918c | 5,224 C vectors × 6 functions; Linux x86_64 |
| `src/core/ngx_string.c` (byte-string subset: 7 functions) | `nginx-core/src/ngx_string_basic.rs` | Differential tests staged (partial module) | Pending | 6,000+ C vectors × 7 functions; Linux x86_64/glibc |

For `ngx_memn2cmp()`, differential tests compare the **sign** of the
result. The C `memcmp()` contract does not guarantee its magnitude.
Other results in the byte-string fixture remain exact comparisons.

## Porting gate

1. Identify functions, platform widths, macros, types, and dependencies.
2. Build C-reference fixtures from the exact fork revision.
3. Implement Rust behavior without modifying original C sources.
4. Run differential tests and workspace regression tests.
5. Review scope and diff; commit/push only after explicit verification.

`ngx_parse.c` includes 64-bit Linux-specific reference limits for this stage.
Its `ngx_atosz` and `ngx_atoof` C implementations are extracted unchanged
from the pinned `src/core/ngx_string.c` for the reference harness.
