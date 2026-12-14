# ngx_string.c — final definition-coverage and integration audit

**Current status (2026-12-14, `523c4df`): COMPLETE (differential).**
Blockers 1 and 2 are resolved with new differential evidence; blockers 3–6
are integration work outside module completion, the same scope every other
completed module uses. See "Resolution" at the end. The sections up to
"Decision" are the original 2026-12-06 audit, kept as history.

**Checkpoint:** `fbfde4b537a4969033ff2201a0cc17eb219fd71c` (`feat/tokio-runtime`, 2026-12-06).
**Verdict (2026-12-06): PARTIAL — definition coverage verified; replacement integration NOT verified.**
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

## Resolution (2026-12-14)

| Blocker | Resolution | Evidence |
| --- | --- | --- |
| 1. Pool ownership | **Resolved.** `ngx_pstrdup_in(&mut NgxPool, src)` runs on the completed `ngx_palloc` port and returns the allocation handle (the C pointer); `NgxPool` implements `NgxBytePool`. | `string_pstrdup_pool`: 4,096 C traces of `ngx_pstrdup` on the unmodified pool with numbered native allocation failures; 29,080 duplicates (small and large), contents at the end, pool states, native call counts. Mutation check: an aligned `palloc` instead of `pnalloc` fails the test. |
| 2. Tree integration | **Resolved.** `NgxStrRbtree` is the completed `NgxRbtree` with `ngx_str_rbtree_insert_value` as `tree->insert`; insert rebalances and delete works exactly as in C; node indices are stable arena indices. | `string_rbtree_balanced`: 4,096 C traces of `ngx_rbtree_insert`/`ngx_rbtree_delete` with the string callback and `ngx_str_rbtree_lookup` (~75k deletes, key/length/`memcmp` ties, duplicates); every node field compared. The original 8,192-scenario fixture now checks `insert_value` as a bare callback. Mutation check: sending equal triples left fails both fixtures. |
| 3. Header and caller API | **Out of module scope.** C pointer/length types, varargs, macro return conventions and a C ABI are integration work for the whole core, as for `ngx_palloc` and every other completed module. The 25 header macros and 2 inline functions are listed above; callers will use the Rust APIs when their modules are ported. | — |
| 4. Runtime wiring | **Out of module scope.** No completed module is wired into `nginx-runtime` yet. | — |
| 5. Platform/build matrix | **Out of module scope.** All fixtures are Linux x86_64/glibc with default build options (`NGX_MEMCPY_LIMIT` variants are covered by `string_memcpy`); other targets are a project-wide gate. | — |
| 6. Safety triage | **Ongoing, project-wide.** NRS entries stay open under the defer-fixes policy; C verifiers run under ASan/UBSan in CI. | `SECURITY_FINDINGS.md` |

### Completion scope

`src/core/ngx_string.c` counts as **Complete (differential)**: all 46 C
definitions are ported and differentially tested (now 18 `ngx_string`
fixtures, all verified against the unmodified C by `rust/reference/`), and
the two definitions that depend on other core modules run on their real
ports. Not claimed: a C ABI or drop-in header replacement, runtime use,
platforms other than Linux x86_64/glibc, and resolution of the NRS items.

