# ngx_string.c — C-to-Rust function coverage audit

**Pinned commit:** `1e0fe41bae142212fa21c6cb167a355ffdf5ccfc` (`feat/tokio-runtime`).
**Unit:** original C function definition, not a Rust helper or fixture.
**Scope:** `src/core/ngx_string.c`; header-only macros and inline functions are
not part of this 46-function count and require separate coverage review.

**Coverage: 42 directly mapped public functions + 4 integrated static
helpers = 46/46 definitions; 0 remaining.**
This is differential-test coverage, **not a claim of complete functional
equivalence**, a production-ready module, or a security audit.

## Directly mapped functions (42)

| C definition | Line | Rust source |
| --- | ---: | --- |
| `ngx_strlow()` | 23 | `rust/crates/nginx-core/src/ngx_string_basic.rs` |
| `ngx_strnlen()` | 35 | `rust/crates/nginx-core/src/ngx_string_basic.rs` |
| `ngx_strcasecmp()` | 636 | `rust/crates/nginx-core/src/ngx_string_basic.rs` |
| `ngx_strncasecmp()` | 662 | `rust/crates/nginx-core/src/ngx_string_basic.rs` |
| `ngx_strnstr()` | 691 | `rust/crates/nginx-core/src/ngx_string_search.rs` |
| `ngx_strstrn()` | 731 | `rust/crates/nginx-core/src/ngx_string_search.rs` |
| `ngx_strcasestrn()` | 754 | `rust/crates/nginx-core/src/ngx_string_search.rs` |
| `ngx_strlcasestrn()` | 786 | `rust/crates/nginx-core/src/ngx_string_search.rs` |
| `ngx_rstrncmp()` | 813 | `rust/crates/nginx-core/src/ngx_string_basic.rs` |
| `ngx_rstrncasecmp()` | 836 | `rust/crates/nginx-core/src/ngx_string_basic.rs` |
| `ngx_memn2cmp()` | 871 | `rust/crates/nginx-core/src/ngx_string_basic.rs` |
| `ngx_atoi()` | 967 | `rust/crates/nginx-core/src/ngx_string_numeric.rs` |
| `ngx_atofp()` | 997 | `rust/crates/nginx-core/src/ngx_string_numeric.rs` |
| `ngx_atosz()` | 1051 | `rust/crates/nginx-core/src/ngx_string_numeric.rs` |
| `ngx_atoof()` | 1079 | `rust/crates/nginx-core/src/ngx_string_numeric.rs` |
| `ngx_atotm()` | 1107 | `rust/crates/nginx-core/src/ngx_string_numeric.rs` |
| `ngx_hextoi()` | 1135 | `rust/crates/nginx-core/src/ngx_string_numeric.rs` |
| `ngx_hex_dump()` | 1173 | `rust/crates/nginx-core/src/ngx_string_base64.rs` |
| `ngx_encode_base64()` | 1187 | `rust/crates/nginx-core/src/ngx_string_base64.rs` |
| `ngx_encode_base64url()` | 1197 | `rust/crates/nginx-core/src/ngx_string_base64.rs` |
| `ngx_decode_base64()` | 1251 | `rust/crates/nginx-core/src/ngx_string_base64.rs` |
| `ngx_decode_base64url()` | 1278 | `rust/crates/nginx-core/src/ngx_string_base64.rs` |
| `ngx_utf8_decode()` | 1360 | `rust/crates/nginx-core/src/ngx_string_utf8.rs` |
| `ngx_utf8_length()` | 1422 | `rust/crates/nginx-core/src/ngx_string_utf8.rs` |
| `ngx_utf8_cpystrn()` | 1449 | `rust/crates/nginx-core/src/ngx_string_utf8.rs` |
| `ngx_escape_uri()` | 1495 | `rust/crates/nginx-core/src/ngx_string_escape_uri.rs` |
| `ngx_unescape_uri()` | 1703 | `rust/crates/nginx-core/src/ngx_string_unescape_uri.rs` |
| `ngx_escape_html()` | 1833 | `rust/crates/nginx-core/src/ngx_string_escape_html_json.rs` |
| `ngx_escape_json()` | 1905 | `rust/crates/nginx-core/src/ngx_string_escape_html_json.rs` |
| `ngx_cpystrn()` | 51 | `rust/crates/nginx-core/src/ngx_string_copy_compare.rs` |
| `ngx_dns_strcmp()` | 896 | `rust/crates/nginx-core/src/ngx_string_copy_compare.rs` |
| `ngx_filename_cmp()` | 927 | `rust/crates/nginx-core/src/ngx_string_copy_compare.rs` |
| `ngx_vslprintf()` | 165 | `rust/crates/nginx-core/src/ngx_string_formatter.rs` |
| `ngx_slprintf()` | 151 | `rust/crates/nginx-core/src/ngx_string_formatter.rs` |
| `ngx_snprintf()` | 137 | `rust/crates/nginx-core/src/ngx_string_formatter.rs` |
| `ngx_sprintf()` | 123 | `rust/crates/nginx-core/src/ngx_string_formatter.rs` |
| `ngx_sort()` | 2079 | `rust/crates/nginx-core/src/ngx_string_sort.rs` |
| `ngx_pstrdup()` | 75 | `rust/crates/nginx-core/src/ngx_string_pstrdup.rs` |
| `ngx_explicit_memzero()` | 2110 | `rust/crates/nginx-core/src/ngx_string_explicit_memzero.rs` |
| `ngx_memcpy()` | 2120 | `rust/crates/nginx-core/src/ngx_string_memcpy.rs` |
| `ngx_str_rbtree_insert_value()` | 1994 | `rust/crates/nginx-core/src/ngx_string_rbtree.rs` |
| `ngx_str_rbtree_lookup()` | 2034 | `rust/crates/nginx-core/src/ngx_string_rbtree.rs` |

## Internal C helpers integrated into Rust (4)

| C definition | Line | Rust equivalent | Coverage |
| --- | ---: | --- | --- |
| `ngx_encode_base64_internal()` | 1207 | `ngx_string_base64.rs::encode()` | Through public Base64 differential fixtures |
| `ngx_decode_base64_internal()` | 1305 | `ngx_string_base64.rs::decode()` | Through public Base64 differential fixtures |
| `ngx_sprintf_num()` | 485 | `ngx_string_format_helpers.rs::ngx_sprintf_num()` | 8,192 C differential fixtures; formatting dispatcher differentially verified |
| `ngx_sprintf_str()` | 571 | `ngx_string_format_helpers.rs::ngx_sprintf_str()` | 8,192 C differential fixtures; formatting dispatcher differentially verified |

## Remaining original definitions (0)

All 46 original C function definitions have mapped Rust implementation or
integrated internal helper coverage. This does **not** complete the module:
header macros, cross-module dependencies, platform paths and runtime contracts
still require separate integration review.

## Recommended sequence

1. Three simple functions ported and verified against 8,192 original C vectors, including both filesystem case modes.
2. Four formatting entrypoints verified with typed Rust arguments and 8,192 original C vectors; no C varargs FFI.
3. `ngx_pstrdup()` byte semantics covered with an injected pool allocation contract and
   8,192 original C fixtures; integrate real `ngx_palloc.c` lifetimes separately.
4. String rbtree insertion and lookup callbacks ported with 8,192 original C
   scenarios; full rotations, rebalancing, deletion and ownership from
   `ngx_rbtree.c` remain separate integration work.
5. Stable `ngx_sort()` differential port verified with 8,192 original C records and comparator-call counts.
6. `ngx_explicit_memzero()` and conditional `ngx_memcpy()` covered by original
   C differential fixtures; the latter tests macro mode and four enabled
   limits with a controlled, returning diagnostic/debug-point hook. Real
   debug-point side effects remain an integration review item.
7. Verify `ngx_string.h` declarations/macros, cross-module dependencies, and
   final differential/regression tests before marking `ngx_string.c` Complete.

## Security / compatibility policy

Do not change original C semantics on valid inputs. Record suspected safety
or compatibility issues in `rust/SECURITY_FINDINGS.md`, then defer hardening
until the complete port unless required to continue safely.
