# C reference verifiers

Every differential fixture in `rust/crates/nginx-core/tests/fixtures/` has a
verifier here. A verifier reads the fixture line by line, recomputes each
expected value with the **unmodified NGINX C code** of this checkout and
compares it with the stored value. This makes the fixtures reproducible
evidence: anyone can confirm that the vectors the Rust tests assert against
really come from the original C implementation.

The programs that originally generated the fixtures were not committed, and
most fixtures hold seeded random inputs, so a byte-identical regeneration is
not possible. Verification proves the property that matters: every stored
output equals the C output for its stored input.

`palloc_faults`, `palloc_cleanup_faults`, `array`, `list`, `queue` and
`rbtree` were created later together with their generators: the same program writes the fixture with
`--generate` (fixed seed) and verifies it otherwise.

## Running

```sh
rust/reference/verify.sh                  # all verifiers, all fixtures
rust/reference/verify.sh parse http_time  # selected verifiers
rust/reference/verify.sh --generate palloc_faults  # regenerate, then verify
CC=clang rust/reference/verify.sh
ASAN_OPTIONS=allocator_may_return_null=1 \
REF_CFLAGS="-fsanitize=address,undefined -fno-sanitize-recover=undefined" \
    rust/reference/verify.sh
```

Requirements: a C compiler, `sh`, `sed`, `awk`, Linux x86_64 with glibc
(the fixtures encode x86_64 widths: 64-bit `size_t`, `off_t`, `time_t`,
signed `char`). CI runs the plain and the sanitizer pass
(`.github/workflows/rust-core.yml`, job `c-reference`).

`verify.sh` refuses to run if `src/` or `auto/` has local modifications,
configures NGINX (`--without-http --without-pcre`) in a temporary copy of
the tree for `ngx_auto_config.h`, compiles the listed NGINX sources straight
from `src/` and links with `--gc-sections`, so unused dependencies of those
files do not need stubs. Without arguments it also fails if a fixture has no
verifier or a verifier names a missing fixture.

## Verifier headers

```c
/*
 * REF-FIXTURE: <fixture>.tsv
 * REF-SOURCES: src/core/ngx_string.c [more NGINX C files]
 * REF-EXTRACT: src/core/ngx_string.c ngx_sprintf_num   (optional, repeatable)
 * REF-LDFLAGS: -Wl,--wrap=close                          (optional)
 */
```

- `REF-EXTRACT` copies one function definition verbatim into
  `extract/<function>.c` at build time. It is used for `static` helpers
  (`ngx_sprintf_num`, `ngx_sprintf_str`), for a second build of a function
  under another compile-time setting (`ngx_filename_cmp` with
  `NGX_HAVE_CASELESS_FILESYSTEM`, `ngx_memcpy` with `NGX_MEMCPY_LIMIT`), and
  to redirect one callee (`ngx_pstrdup` with a fixture `ngx_pnalloc`).
- `REF-LDFLAGS` with `--wrap` observes system calls made by NGINX code:
  `free()` counts in the pool lifecycle fixtures, deterministic `close()` and
  `unlink()` results in `palloc_cleanup`. No real file is touched.

## Files

| File | Purpose |
| --- | --- |
| `verify.sh` | build and run the verifiers |
| `common.h` | fixture reader, hex helpers, comparisons, `ref_split`, report |
| `rng.h` | fixed-seed xorshift64* sequence shared by all generators |
| `stubs.h` | `ngx_cycle` and a no-op `ngx_log_error_core()` |
| `palloc_common.h` | `ngx_pool_t` introspection in fixture notation |
| `palloc_trace.h` | A/N/C/M/F/R pool trace interpreter (step-wise), `free()` counter |
| `palloc_faults.h` | numbered `posix_memalign`/`malloc` failure injection |
| `<fixture>.c` | one verifier per fixture; its header comment documents the columns and any input the C code cannot take (guarded calls) |

## Adding a fixture

1. Prefer one program that generates and verifies: handle `--generate` in
   `main()` and print the fixture to stdout (see `palloc_faults.c`). Keep
   it deterministic: fixed seed, no addresses or time in the output.
2. Write `<name>.c` with the headers above. Call the C code exactly as NGINX
   callers do; when an input is outside the C contract (undefined pointer
   arithmetic, `n == 0` reads), do not call C and document the guard.
3. `rust/reference/verify.sh <name>` must pass, also with sanitizers.
