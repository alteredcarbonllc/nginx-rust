# ngx_hash.c — port audit

**Status:** Partial — groups 1–3 of 4 ported and differentially tested
(`68fe5b6`, `ccdca9a`). Source: unmodified `src/core/ngx_hash.c` (1,013 lines) and
`ngx_hash.h`.

## Definitions

| Line | C definition | Group | Rust | Status |
| --- | --- | --- | --- | --- |
| 13 | `ngx_hash_find` | 2 exact hash | `NgxHash::find` | Differential tests pass |
| 252 | `ngx_hash_init` (+ `NGX_HASH_ELT_SIZE`) | 2 exact hash | `ngx_hash_init` | Differential tests pass |
| 635 | `ngx_hash_key` (+ `ngx_hash` macro) | 1 keys | `ngx_hash_key`, `ngx_hash` | Differential tests pass |
| 650 | `ngx_hash_key_lc` | 1 keys | `ngx_hash_key_lc` | Differential tests pass |
| 665 | `ngx_hash_strlow` | 1 keys | `ngx_hash_strlow` | Differential tests pass |
| 53 | `ngx_hash_find_wc_head` | 3 wildcard | `NgxWildcardHash::find_wc_head` | Differential tests pass |
| 147 | `ngx_hash_find_wc_tail` | 3 wildcard | `NgxWildcardHash::find_wc_tail` | Differential tests pass |
| 211 | `ngx_hash_find_combined` | 3 wildcard | `ngx_hash_find_combined` | Differential tests pass |
| 490 | `ngx_hash_wildcard_init` | 3 wildcard | `ngx_hash_wildcard_init` | Differential tests pass |
| 683 | `ngx_hash_keys_array_init` | 4 key builder | — | Not started |
| 738 | `ngx_hash_add_key` | 4 key builder | — | Not started |

`#if 0` blocks (debug logging) are not compiled and not ported.

## Evidence

- `hash_key`: 8,192 C vectors × `ngx_hash_key`, `ngx_hash_key_lc`,
  `ngx_hash_strlow` (value and bytes), inputs with high bytes and NUL.
- `hash`: 4,096 C builds of `ngx_hash_init` on the unmodified pool with
  numbered native allocation failures (pool blocks, large buffers and the
  temporary `ngx_alloc` array), followed by `ngx_hash_find` lookups:
  - parameters: `max_size` 0..1024 and 10,001..12,000 (the
    `start = max_size - 1000` rule), `bucket_size` 0, 7, 32..4,096, 65,472,
    65,473; caller-owned `ngx_hash_t` or one allocated with a wildcard
    header; NULL-data names, NULL values, colliding hashes, long names;
  - compared: result, every log message in order (`max`, `bucket_large`,
    `bucket`, `optimal`, native `alloc` failures), table size, which pool
    allocations were made, the full walk of every bucket (element offsets
    from the cacheline-aligned region start, lengths, values, stored names,
    terminator offset), lookup results, pool block/large states and native
    call counts;
  - 1,823 successful builds; mutation check: dropping the large-table start
    rule fails the test.

## Notes

- `ngx_hash_init` aligns the element region by the **real address**
  (`ngx_align_ptr(elts, ngx_cacheline_size)`); the padding before it is
  address-dependent, so layouts are compared relative to the aligned start.
  Padding bytes are never written by C and are not compared.
- Element names are stored lowercased (`ngx_strlow`) and `ngx_hash_find`
  compares bytes exactly; a NULL value ends its bucket and hides the names
  after it. Both reproduced.
- Pinned target: 8-byte pointers, `ngx_cacheline_size` 64.
- NRS-044: `bucket_size` 8..23 with no name that has data divides by zero
  in C; Rust returns `NgxHashError::DivisionByZero`. Not generated.
- `hash_wildcard`: 4,096 C builds of an exact, a leading and a trailing
  server-name hash the way `ngx_http.c` builds them: names converted as
  `ngx_hash_add_key` stores them ("*.example.com" -> "com.example.",
  ".example.com" -> "com.example", "www.example.*" -> "www.example"),
  conflicting pairs left out, lists sorted with `ngx_dns_strcmp`. Pools are
  shared (`pool == temp_pool`, with numbered native allocation failures)
  or split (no faults, calls summed). Compared: results, log messages,
  recursive dumps of every nested `ngx_hash_wildcard_t` (header slot,
  value, size, full bucket walks with tagged values), lookups through
  `ngx_hash_find_wc_head`, `ngx_hash_find_wc_tail` and
  `ngx_hash_find_combined`, both pools' states and native calls. 2,226
  complete builds, 14,631 nested hashes (both `10` and `11` tags), 4,512
  `01`-tagged values, 11,871 combined hits. Mutation check: dropping the
  "`11` at `n == 0` is NULL" rule fails the test.
- Tagged values: C stores `pointer | tag` in the element; Rust stores
  `(node index << 2) | tag`, so the tag bits mean the same. Data values must
  be pointer-aligned (multiples of 4); Rust refuses others
  (`MisalignedValue`) instead of misreading them as tags.
- NRS-045: an exact duplicate of a dot-free name in one group makes C
  compute a `SIZE_MAX` length; Rust returns `DuplicateWildcardName`.
  `ngx_hash_add_key` never produces duplicates (`NGX_BUSY`).
