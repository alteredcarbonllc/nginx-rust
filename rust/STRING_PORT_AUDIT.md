# ngx_string.c — C-to-Rust function coverage audit

**Pinned commit:** `1e0fe41bae142212fa21c6cb167a355ffdf5ccfc` (`feat/tokio-runtime`).
**Unit:** original C function definition, not a Rust helper or fixture.
**Scope:** `src/core/ngx_string.c`; header-only macros and inline functions are
not part of this 46-function count and require separate coverage review.

**Coverage: 32 directly mapped public functions + 4 integrated static
helpers = 36/46 definitions; 10 remaining.**
This is differential-test coverage, **not a claim of complete functional
equivalence**, a production-ready module, or a security audit.

## Directly mapped functions (32)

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

## Internal C helpers integrated into Rust (4)

| C definition | Line | Rust equivalent | Coverage |
| --- | ---: | --- | --- |
| `ngx_encode_base64_internal()` | 1207 | `ngx_string_base64.rs::encode()` | Through public Base64 differential fixtures |
| `ngx_decode_base64_internal()` | 1305 | `ngx_string_base64.rs::decode()` | Through public Base64 differential fixtures |
| `ngx_sprintf_num()` | 485 | `ngx_string_format_helpers.rs::ngx_sprintf_num()` | 8,192 C differential fixtures; formatting dispatcher pending |
| `ngx_sprintf_str()` | 571 | `ngx_string_format_helpers.rs::ngx_sprintf_str()` | 8,192 C differential fixtures; formatting dispatcher pending |

## Remaining original definitions (10)

| Dependency group | C definition | Line |
| --- | --- | ---: |
| Allocation / pool | `ngx_pstrdup()` | 75 |
| Formatting / variadic interface | `ngx_sprintf()` | 123 |
| Formatting / variadic interface | `ngx_snprintf()` | 137 |
| Formatting / variadic interface | `ngx_slprintf()` | 151 |
| Formatting / variadic interface | `ngx_vslprintf()` | 165 |
| String red-black tree | `ngx_str_rbtree_insert_value()` | 1994 |
| String red-black tree | `ngx_str_rbtree_lookup()` | 2034 |
| Sorting / allocator | `ngx_sort()` | 2079 |
| Memory / conditional compilation | `ngx_explicit_memzero()` | 2110 |
| Memory / conditional compilation | `ngx_memcpy()` | 2120 |

## Recommended sequence

1. Three simple functions ported and verified against 8,192 original C vectors, including both filesystem case modes.
2. Two static formatting helpers ported and tested against 8,192 exact C vectors. Next port the
   `ngx_sprintf*` variadic wrappers/dispatcher using a typed Rust argument API,
   including platform widths and C variadic promotion rules.
3. Coordinate `ngx_pstrdup()` with `ngx_palloc.c` and ownership/lifetime model.
4. Coordinate string rbtree helpers with `ngx_rbtree.c` and node/sentinel types.
5. Port `ngx_sort()` after allocator/callback contracts and verify stable-order semantics.
6. Port `ngx_explicit_memzero()` and conditional `ngx_memcpy()` with explicit memory
   erasure, compiler barriers and `NGX_MEMCPY_LIMIT` build-configuration review.
7. Verify `ngx_string.h` declarations/macros, cross-module dependencies, and
   final differential/regression tests before marking `ngx_string.c` Complete.

## Security / compatibility policy

Do not change original C semantics on valid inputs. Record suspected safety
or compatibility issues in `rust/SECURITY_FINDINGS.md`, then defer hardening
until the complete port unless required to continue safely.
