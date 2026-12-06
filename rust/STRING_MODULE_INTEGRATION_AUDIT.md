# ngx_string.c — final definition-coverage and integration audit

**Checkpoint:** `fbfde4b537a4969033ff2201a0cc17eb219fd71c` (`feat/tokio-runtime`, 2026-12-06).
**Verdict: PARTIAL — definition coverage verified; replacement integration NOT verified.**
**Scope:** pinned original `src/core/ngx_string.c` and `ngx_string.h`, Rust
`nginx-core` crate, current `nginx-runtime` crate and current porting registers.
No original C files or Rust implementation files were changed by this audit.

## Verified evidence

| Audit gate | Result |
| --- | --- |
| Original C definitions | **46/46 mapped**, checked against actual source definitions and line numbers |
| Direct mappings | **42**, including 2 renamed string-tree callback adapters |
| Integrated static C helpers | **4** |
| C header declarations for those 42 functions | Names checked |
| Exported Rust source modules and mapped symbols | Checked |
| Recorded differential fixtures | **15** referenced files present and nonempty |
| Original C source | Byte-identical Git blob to pinned `1e0fe41bae142212fa21c6cb167a355ffdf5ccfc` |
| Cargo | `fmt --check`, `check --workspace --locked`, full debug and release tests passed |
| Deferred review findings | NRS-001 through NRS-031 recorded (not resolved) |
| Core module inventory | **4/43 complete**, `ngx_string.c` stays **Partial** |
| Final `ngx_memcpy` commit reference | `fbfde4b53` verified (placeholder corrected in this audit documentation checkpoint) |

## Header/API inventory outside the 46-definition counter

`ngx_string.h` also declares NGINX C types, macros and conditional inline APIs.
They are **not** counted by `STRING_PORT_AUDIT.md` and are not proven to have
drop-in Rust counterparts by this audit.

- `ngx_*` macro names found (25): `ngx_base64_decoded_length`, `ngx_base64_encoded_length`, `ngx_copy`, `ngx_cpymem`, `ngx_memcmp`, `ngx_memcpy`, `ngx_memmove`, `ngx_memset`, `ngx_memzero`, `ngx_movemem`, `ngx_null_string`, `ngx_qsort`, `ngx_str_null`, `ngx_str_set`, `ngx_strchr`, `ngx_strcmp`, `ngx_string`, `ngx_strlen`, `ngx_strncmp`, `ngx_strstr`, `ngx_tolower`, `ngx_toupper`, `ngx_value`, `ngx_value_helper`, `ngx_vsnprintf`.
- C inline functions found: `ngx_copy()`, `ngx_strlchr()`.
- Types requiring layout/lifetime mapping include `ngx_str_t`,
  `ngx_variable_value_t`, `ngx_keyval_t`, and `ngx_str_node_t`.
- The C formatting API uses varargs/`va_list`; the Rust API uses typed
  `NgxFormatArg`. An ABI-compatible replacement/wrapper is not yet present.
- With `NGX_MEMCPY_LIMIT=0`, the C `ngx_memcpy` macro has void expression
  semantics; the Rust safe adapter returns a borrowed destination slice.

## Integration blockers — MUST NOT mark module Complete yet

1. **Pool ownership:** `ngx_pstrdup()` uses an injected `NgxBytePool` trait;
   `ngx_palloc.c` is Not started. Verify actual allocator allocation,
   lifetime, and failure contracts after the pool module is ported.
2. **Tree integration:** string-tree insert/lookup use owned indices and an
   unbalanced adapter. `ngx_rbtree.c` is Not started; rotations, deletion,
   sentinel identity, balancing and stable node references are not integrated.
3. **Header and caller API:** C pointer/length types, inline functions,
   macro return-value conventions, format varargs and call sites have not
   been reconciled with Rust-facing APIs. Count 46 C definitions separately.
4. **Runtime wiring:** `nginx-runtime/Cargo.toml` does not depend on
   `nginx-core` yet. A running NGINX server does not consume this module.
5. **Platform/build matrix:** differential fixtures are predominantly Linux
   x86_64; check 32-bit widths, other OS/libc locales and flags, and
   the actual `NGX_MEMCPY_LIMIT`/debug-log/debug-point behavior at integration.
6. **Safety and optimization:** NRS-001..031 require later triage; check
   callers, sanitizer/fuzz coverage, memory bounds and optimized
   zeroization across target architectures without silently changing C
   compatibility behavior.
## Documentation correction (resolved)

The audit detected a `This commit` placeholder in the `ngx_memcpy` row of
`PORTING.md`. This documentation-only checkpoint replaced it with
`fbfde4b53`; no implementation code, test fixtures, or original C changed.
This correction does not close any of the six integration blockers above.

## Decision

**Do not increment completed core modules from 4/43 to 5/43 now.**
The work establishes full *definition-level* differential coverage (46/46),
not complete source/header ABI parity or production integration.
Keep `src/core/ngx_string.c` Partial until integration blockers are addressed
or the project formally narrows the definition of its completion gate.
Next: inventory C-header call sites and dependency contracts, then coordinate
`ngx_palloc.c` and `ngx_rbtree.c` without altering original NGINX C.
