# NGINX → Rust: security and compatibility findings

**Policy:** This is a review backlog, **not** a list of confirmed vulnerabilities.
Log findings during the C-to-Rust rewrite. **Defer behavioral/security-hardening
changes until the full code port is complete**, unless an issue prevents safe
research, testing, or further development. Keep exact original semantics in
compatibility tests; record divergences explicitly if unavoidable.

**Reference:** `alteredcarbonllc/nginx-rust`, branch `feat/tokio-runtime`,
reviewed through commit `f4bf0375b` (2026-12-06). These findings concern the
original C implementation unless the row says otherwise.

## Findings

### NRS-001 — Pointer past the end in HTTP-date scanning (C undefined-behavior candidate)

- **Location:** `src/core/ngx_parse_time.c`, `ngx_parse_http_time()`.
- **Evidence:** The first loop scans for `','` or `' '`; if neither occurs, `p`
  reaches `end`. The following `for (p++; p < end; p++)` advances `p` beyond
  the end of the object, then `end - p` is evaluated. In C this is outside
  the bounds of defined pointer arithmetic even if the branch returns an error.
- **Rust port:** `rust/crates/nginx-core/src/ngx_parse_http_time.rs` uses
  integer offsets, checked slice access and `saturating_sub`.
- **Status:** Source-level UB candidate; **no exploitation or runtime impact
  demonstrated**. Verify with UBSan/ASan and targeted malformed-date tests.
- **Action:** Audit C callers, path reachability, and hardening after full port.

### NRS-002 — Direct pointer dereferences in HTTP-date parser (bounds-review item)

- **Location:** `src/core/ngx_parse_time.c`, `ngx_parse_http_time()`.
- **Evidence:** Uses `*p`, `*(p + 1)`, `*(p + 2)`, `*(p + 3)` while advancing
  through several date grammars. Some length checks exist; **no specific
  out-of-bounds read has been established** for these accesses.
- **Rust port:** Bounds-checked byte access via `input.get(...)`.
- **Status:** Needs branch-by-branch length proof or sanitizer/fuzz coverage;
  **not a confirmed memory-safety vulnerability**.
- **Action:** Review all truncation lengths and syntax paths after full port.

### NRS-003 — Partial month-name validation in HTTP dates

- **Location:** `src/core/ngx_parse_time.c`, `ngx_parse_http_time()`.
- **Evidence:** Month dispatch uses only a few characters to distinguish
  names, rather than checking all three characters of the abbreviation.
- **Rust port:** Intentionally preserves the same shortcuts for differential
  compatibility.
- **Status:** Lenient input validation; security consequences **not established**.
- **Action:** Evaluate whether strict parsing is desirable only after full port;
  document any compatibility impact.

### NRS-004 — Day zero accepted by the calendar-range check

- **Location:** `src/core/ngx_parse_time.c`, `ngx_parse_http_time()`.
- **Evidence:** After parsing two decimal digits for the day, the calendar
  check rejects `day > mday[month]` (with a leap-day exception) but does not
  reject `day == 0`.
- **Rust port:** Intentionally retains C behavior.
- **Status:** Invalid-date acceptance, **not a confirmed security vulnerability**.
- **Action:** Add explicit compatibility/strictness regression cases and
  determine whether a strict API should reject day zero after full port.

### NRS-005 — Error sentinel collides with a legitimate Unix timestamp

- **Location:** `src/core/ngx_parse_time.c`, `ngx_parse_http_time()`;
  `rust/crates/nginx-core/src/ngx_parse_http_time.rs` public compatibility API.
- **Evidence:** `-1` is used as `NGX_ERROR` even though it also represents
  `1969-12-31T23:59:59Z` as a signed Unix timestamp. The Rust port retains
  `i64` with the sentinel, not a distinct public `Result`.
- **Status:** API ambiguity; no exploitation demonstrated.
- **Action:** After full port, consider an internal `Result`-returning API with
  a compatibility adapter at any NGINX-visible boundary.

### NRS-006 — Signed left shift in MurmurHash2 C source (UB candidate)

- **Location:** `src/core/ngx_murmurhash.c`, `ngx_murmur_hash2()`.
- **Evidence:** `data[3] << 24` is evaluated after integer promotion of
  `u_char` to `int` on typical 32-bit-int platforms. For byte values >= 128,
  the mathematical result is not representable as a signed `int`: a C
  undefined-behavior candidate despite subsequent use in `uint32_t`.
- **Rust port:** Explicit `u32` byte assembly and `wrapping_mul` as intended
  by the algorithm; reference vectors passed.
- **Status:** Source-level UB candidate; no practical exploit established.
- **Action:** Run minimal UBSan reproducer, evaluate compiler behavior and
  any C compatibility constraints after the full port.

### NRS-007 — Host-specific integer/time widths in existing differential tests

- **Location:** `src/core/ngx_parse.c`, `src/core/ngx_string.c`,
  `src/core/ngx_parse_time.c`; Rust ports and their fixtures.
- **Evidence:** Current vectors and numeric limits were validated on Linux
  x86_64 with 64-bit `size_t`/`off_t`/`time_t`/`ngx_int_t`. NGINX supports
  other build configurations, whose maximum values and semantics can differ.
- **Status:** Portability/coverage gap, **not a confirmed vulnerability**.
- **Action:** After full port, decide supported target matrix and add reference
  builds and differential tests for those targets.

### NRS-008 — Pointer subtraction before string buffer in C case-insensitive search (precondition audit)

- **Location:** `src/core/ngx_string.c`, `ngx_strlcasestrn()`.
- **Evidence:** The C implementation evaluates `last -= n` before checking
  whether the search string's length fits inside the caller-supplied range.
  If `n` exceeds the available range, pointer arithmetic may fall outside the
  containing object; calling-contract assumptions require verification.
- **Rust port:** `ngx_string_search.rs` uses bounded slices, checks that the
  search bound fits in the provided input, and rejects impossible ranges.
  This avoids invalid pointer arithmetic on inputs outside the C contract.
- **Status:** Potential undefined-behavior candidate on invalid caller input;
  **not a confirmed reachable vulnerability**.
- **Action:** After the full port, check all callers and malformed-input paths,
  and examine this boundary under sanitizers/fuzzing.

### NRS-009 — NUL termination and needle-length preconditions in C substring search

- **Location:** `src/core/ngx_string.c`: `ngx_strnstr()`, `ngx_strstrn()`,
  `ngx_strcasestrn()` and related callers.
- **Evidence:** The C implementations dereference the first needle byte and
  traverse NUL-terminated arguments; `ngx_strstrn()` and `ngx_strcasestrn()`
  assume `n` matches the needle length minus one. Missing NUL terminators or
  inconsistent lengths can violate the implied readable-memory contract.
- **Rust port:** `ngx_string_search.rs` accepts byte slices and derives the
  needle length from the data; tests cover embedded NUL and bounded searches.
- **Status:** Caller-precondition review item; **not a confirmed reachable
  memory-safety vulnerability**.
- **Action:** Audit all C callers, including buffer ownership and termination,
  after the full port. Fuzz malformed or truncated arguments separately.

### NRS-010 — Signed-char promotion in C case-insensitive substring search

- **Location:** `src/core/ngx_string.c`, `ngx_strcasestrn()`.
- **Evidence:** The first needle byte is read through `char *s2` and promoted
  to `ngx_uint_t`. On Linux x86_64 where `char` is signed, bytes >= `0x80`
  become large unsigned values and cannot equal the unsigned haystack byte.
  The bounded `ngx_strlcasestrn()` receives `u_char *s2` and behaves differently.
- **Rust port:** Explicitly preserves Linux signed-`char` matching semantics
  for differential compatibility; this is *not* a generic Unicode fold.
- **Status:** Observed C/Rust compatibility quirk; **not a demonstrated
  security vulnerability**. Depends on target platform `char` signedness.
- **Action:** After the complete port, assess callers and decide whether
  platform-independent high-byte comparisons are an intentional improvement.


### NRS-011 — Base64 decoder ignores suffix after first padding character

- **Location:** `src/core/ngx_string.c`, `ngx_decode_base64_internal()`.
- **Evidence:** The C decoder scans until the first `=` and validates/decodes
  only the preceding prefix; it does not inspect the remainder of the input.
  For example, `Zg==garbage` decodes to `f`. Noncanonical padding and suffixes
  may therefore be accepted by the original implementation.
- **Rust port:** `ngx_string_base64.rs` reproduces this behavior for differential
  compatibility on Linux x86_64; malformed prefixes are still rejected.
- **Status:** Confirmed permissive parsing behavior, **not a demonstrated
  exploitable vulnerability**. Security impact depends on callers and protocol.
- **Action:** After the complete port, audit callers and whether strict Base64
  validation is desirable; document any backwards-compatibility break.

### NRS-012 — C UTF-8 decoder accepts non-continuation high bytes

- **Location:** `src/core/ngx_string.c`, `ngx_utf8_decode()`.
- **Evidence:** Each following byte is rejected only when `i < 0x80`,
  not when `(i & 0xc0) != 0x80`; consequently `0xc2 0xff` can return
  a code point even though it is not valid UTF-8.
- **Rust port:** Preserves this exact validation to match the C reference.
- **Status:** Input-validation discrepancy; **not a confirmed vulnerability**.
- **Action:** Review UTF-8 consumers and security expectations after full port.

### NRS-013 — Zero-length `ngx_utf8_decode()` input violates C preconditions

- **Location:** `src/core/ngx_string.c`, `ngx_utf8_decode()`.
- **Evidence:** `u = **p` reads before checking `n`; `n - 1` underflows
  when `n == 0`. Calling this function with no readable first byte can
  read outside the supplied object or process unbounded bytes.
- **Rust port:** Returns `None` for an empty input slice.
- **Status:** C caller-precondition review item; reachability unknown.
- **Action:** Audit callers and malformed/truncated inputs after full port.

### NRS-014 — UTF-8 copying decrements output counter per iteration

- **Location:** `src/core/ngx_string.c`, `ngx_utf8_cpystrn()`.
- **Evidence:** `while (--n)` reduces `n` once, but its inner `while
  (src < next)` may write 2-4 bytes for that iteration, then writes a
  trailing NUL. Whether this exceeds destination capacity depends on
  the caller's allocation and intended interpretation of `n`.
- **Rust port:** Reproduces the observed output in an owned vector,
  avoiding destination-buffer overflow in Rust.
- **Status:** Bounds/contract review item; **not a confirmed vulnerability**.
- **Action:** Check destination allocations and actual `n` arguments in
  all original C call sites after the full port.


### NRS-015 — Unchecked escape type and destination capacity (caller-contract audit)

- **Location:** `src/core/ngx_string.c`, `ngx_escape_uri()`.
- **Evidence:** The C implementation indexes `map[type]` and `map_char[type]`
  without checking the numeric `type` (supported values: 0..7). When `dst` is
  non-NULL, the function writes either 1 or 3 bytes per input byte, with no
  destination capacity parameter. Both behaviors depend on caller preconditions.
- **Rust port:** `ngx_string_escape_uri.rs` rejects unsupported modes with
  `None` and uses a dynamically allocated buffer sized from checked counts.
  All valid modes preserve NGINX's output and count semantics.
- **Status:** Possible out-of-bounds behavior if C caller preconditions are
  violated; **no reachable vulnerability has been established**.
- **Action:** Audit callers and their allocation arithmetic after full port;
  exercise supported modes and boundary sizes with sanitizers/fuzzing.


### NRS-016 — Permissive malformed-percent handling and early URI termination

- **Location:** `src/core/ngx_string.c`, `ngx_unescape_uri()`.
- **Evidence:** On malformed `%` sequences the C state machine can discard the
  percent sign and/or subsequent bytes (`%Z` becomes `Z`, `%2Z` yields no
  bytes). With `NGX_UNESCAPE_URI` or `NGX_UNESCAPE_REDIRECT` it stops after a
  literal `?` or eligible decoded `%3F`, leaving unread source bytes.
- **Rust port:** `ngx_string_unescape_uri.rs` reproduces both output and source
  pointer advancement, including mixed flags and truncated sequences.
- **Status:** Observed permissive parsing/early-stop behavior; **no proven
  security vulnerability**. Impact requires auditing caller/protocol usage.
- **Action:** After the full port, audit routing and validation consumers for
  inconsistent interpretation of malformed encodings and query delimiters.

### NRS-017 — Unescape destination capacity is a C caller precondition

- **Location:** `src/core/ngx_string.c`, `ngx_unescape_uri()`.
- **Evidence:** The C function receives a `dst` pointer but no output-buffer
  capacity; callers must reserve adequate storage. Its emitted output is no
  larger than the consumed input on valid readable buffers, but no dynamic
  destination-bound check is performed.
- **Rust port:** Uses an owned vector with checked reservation, preserving
  output and pointer offsets without raw destination writes.
- **Status:** Caller-contract audit item; **no reachable overflow proven**.
- **Action:** After the full port, audit output allocation and in-place
  caller assumptions; investigate unusual input under sanitizers/fuzzing.

### NRS-018 — HTML escape scope excludes single quotes (context audit)

- **Location:** `src/core/ngx_string.c`, `ngx_escape_html()`.
- **Evidence:** The original escapes only `<`, `>`, `&`, and double quote (`"`).
  A single quote (`'`) is emitted unchanged; suitability depends on whether
  callers insert the output into text, double-quoted, or single-quoted HTML
  attributes. This is not a universal context-sensitive HTML sanitizer.
- **Rust port:** `ngx_string_escape_html_json.rs` intentionally preserves the
  same four substitutions, including unchanged apostrophes.
- **Status:** Contextual encoding/caller review item; **not a confirmed
  reachable injection vulnerability**.
- **Action:** After complete port, audit HTML output contexts and determine
  whether any callers require a context-specific encoding API.

### NRS-019 — JSON escaping passes high bytes through without UTF-8 validation

- **Location:** `src/core/ngx_string.c`, `ngx_escape_json()`.
- **Evidence:** The function escapes JSON-special and control bytes but copies
  all bytes `>= 0x80` unchanged. Invalid UTF-8 input therefore remains invalid
  UTF-8 in output, unless an upstream contract ensures valid text.
- **Rust port:** `ngx_string_escape_html_json.rs` preserves raw byte behavior
  for compatibility rather than converting to a Unicode `str`.
- **Status:** Input encoding contract review; **not a confirmed vulnerability**.
- **Action:** After full port, check upstream input validation and consumers,
  and decide if a separate strict Unicode JSON API is needed.

### NRS-020 — `ngx_cpystrn()` destination capacity and source termination contract

- **Location:** `src/core/ngx_string.c`, `ngx_cpystrn()`.
- **Evidence:** For `n > 0`, the original writes up to `n` bytes, including a
  terminal NUL; it has no destination-capacity parameter and assumes a
  readable NUL-terminated source (or at least `n-1` readable bytes).
- **Rust port:** Bounds-checks the destination slice, returns the equivalent
  pointer offset, and treats the slice boundary as an implicit source NUL.
- **Status:** C caller-precondition review item; **no vulnerability proven**.
- **Action:** Audit C callers' buffer sizes after full port.

### NRS-021 — File-name comparison depends on build mode and C locale

- **Location:** `src/core/ngx_string.c`, `ngx_filename_cmp()`.
- **Evidence:** Case folding is enabled only for `NGX_HAVE_CASELESS_FILESYSTEM`.
  When enabled, `tolower()` depends on the active C locale. Slash sorts
  below other non-NUL bytes, but an actual NUL is handled separately.
- **Rust port:** Exposes the build-mode choice explicitly and matches both
  original C builds under C locale, preserving byte-wise slash ordering.
- **Status:** Portability and configuration-review item; **not a vulnerability**.
- **Action:** Audit target builds, locale assumptions and call sites after port.

### NRS-022 — DNS comparison is an ASCII byte-order contract, not IDNA

- **Location:** `src/core/ngx_string.c`, `ngx_dns_strcmp()`.
- **Evidence:** Only ASCII `A`–`Z` is folded, and dot is remapped to space
  for ordering after a mismatch. Non-ASCII bytes are not Unicode-folded.
- **Rust port:** Intentionally preserves the original C byte semantics.
- **Status:** Compatibility/caller-validation review item; **no exploitation demonstrated**.
- **Action:** Audit upstream DNS-name normalization assumptions after full port.

### NRS-023 — Formatting helper output capacity is a C caller contract

- **Location:** `src/core/ngx_string.c`, `ngx_sprintf_num()` and `ngx_sprintf_str()`.
- **Evidence:** Both C helpers accept a destination end pointer, but cannot
  validate whether it belongs to the actual destination allocation. Wider
  format fields are clipped at `last`; the unbounded `ngx_sprintf()` wrapper
  passes `(void *) -1` as the end pointer and relies on caller storage.
- **Rust port:** `ngx_string_format_helpers.rs` accepts bounded destination
  slices and preserves truncation and byte ordering on valid C inputs.
- **Status:** Caller-contract/portability review; **not a proven vulnerability**.
- **Action:** Audit formatting call-site destination sizes after full port.

### NRS-024 — C-string sentinel and pointer subtraction in hex-format helper

- **Location:** `src/core/ngx_string.c`, `ngx_sprintf_str()`.
- **Evidence:** `len == (size_t)-1` enables NUL-terminated reads, requiring a
  readable terminator; hex branches check `buf < last - 1`, which may form
  an out-of-object pointer if `last` is at the start of its allocation.
- **Rust port:** Treats source slice boundaries as virtual NUL and writes only
  complete hexadecimal byte pairs into bounded destination slices.
- **Status:** Caller-precondition and potential C pointer-UB review item;
  **not a confirmed reachable defect**.
- **Action:** Review zero-capacity and unterminated call sites after full port.

### NRS-025 — C formatting varargs and caller-supplied buffer bounds

- **Location:** `src/core/ngx_string.c`, `ngx_sprintf()`, `ngx_snprintf()`,
  `ngx_slprintf()`, `ngx_vslprintf()`.
- **Evidence:** `ngx_sprintf()` uses an effectively unbounded `last` pointer;
  all entrypoints depend on the caller providing the exact C argument types
  expected by format specifiers. A mismatch is outside the valid varargs
  contract. The bounded variants rely on caller-supplied buffer limits.
- **Rust port:** `ngx_string_formatter.rs` uses checked typed arguments and
  bounded destination slices; valid typed cases match original C references.
- **Status:** Contract and compatibility review item; **no confirmed
  reachable vulnerability**.
- **Action:** Audit actual caller formats, buffer allocations, and platform
  type widths after full port; keep compatibility and hardening separate.

### NRS-026 — Floating-point formatting has range and precision assumptions

- **Location:** `src/core/ngx_string.c`, `ngx_vslprintf()` (`%f`).
- **Evidence:** The C formatter converts a double to `int64_t` and builds a
  fractional scale in `ngx_uint_t`; out-of-range values or excessive precision
  may violate arithmetic preconditions. This differential stage exercises
  finite in-range fractions and a bounded precision matrix.
- **Rust port:** Rejects values/precision that cannot be represented safely,
  without claiming C-equivalence outside its defined arithmetic domain.
- **Status:** Caller-contract and portability review; **no confirmed
  reachable security vulnerability**.
- **Action:** Audit format consumers and test additional platform widths and
  floating-point edge cases before marking full compatibility.


### NRS-027 — `ngx_sort` depends on caller record-size and comparator contracts

- **Location:** `src/core/ngx_string.c`, `ngx_sort()` (lines 2079–2106).
- **Evidence:** The C implementation multiplies `n * size` and advances raw
  pointers without validating the element size, allocation length or comparator
  consistency. `ngx_alloc(size, ...)` can return NULL, causing a silent no-op.
  `size == 0` and invalid pointers are outside the supported differential stage.
- **Rust port:** `ngx_string_sort.rs` validates record alignment and size,
  uses a fallible temporary allocation, and preserves C stable insertion-sort
  output and comparator-call counts on valid layouts.
- **Status:** Caller-contract and allocation-failure behavior review;
  **no reachable vulnerability demonstrated**.
- **Action:** After the full port, review callers and error propagation,
  comparator consistency, overflow limits and allocation-failure handling.

### NRS-028 — Pool-backed string duplication has caller length and lifetime contracts

- **Location:** `src/core/ngx_string.c`, `ngx_pstrdup()`; allocation via
  `src/core/ngx_palloc.c`, `ngx_pnalloc()`.
- **Evidence:** The C function requests exactly `src->len` bytes and copies
  exactly that number with `ngx_memcpy()`, without appending a NUL. It returns
  NULL on allocation failure, and the returned pointer belongs to the pool.
  Treating the returned bytes as a terminated string or retaining them after
  pool destruction violates the caller contract. Source bounds are assumed.
- **Rust port:** `ngx_string_pstrdup.rs` borrows a destination slice from an
  injected allocator, checks capacity, copies exactly the input bytes and
  returns `None` on allocation failure. The actual Rust pool implementation
  and its lifetime semantics are **not yet integrated**.
- **Status:** Caller-contract / integration review item, **not a confirmed
  reachable vulnerability**; differential fixtures cover byte copying and
  controlled allocation success/failure, not full NGINX pool lifecycle.
- **Action:** After the full port, audit callers' termination assumptions,
  allocation failures and pool ownership; integrate with the eventual
  `ngx_palloc.c` Rust implementation and test pool lifetime behavior.

### NRS-029 — String tree lookup and insertion depend on node ownership and rebalancing

- **Location:** `src/core/ngx_string.c`, `ngx_str_rbtree_insert_value()` and
  `ngx_str_rbtree_lookup()`; `src/core/ngx_rbtree.c` balances the full tree.
- **Evidence:** The C insertion callback orders by `ngx_uint_t` key, byte
  length and raw `memcmp`, with identical triples going right. It establishes
  parent links and red color using a sentinel. Lookup takes a 32-bit hash,
  returning the first exact match encountered on its search path. External
  `ngx_rbtree_insert()` balances the tree after this callback; stale pointers
  or bypassing rebalancing change behavior and can lead to deep trees.
- **Rust port:** An index-based, owned-byte representation matches 8,192
  *unmodified original C* unbalanced insertion/lookup scenarios, including
  node links, colors, hash collisions, duplicates and embedded NUL. This
  adapter is **not** the full NGINX red-black-tree implementation.
- **Status:** Integration and caller-contract review; **no demonstrated
  reachable vulnerability**.
- **Action:** After the complete port, integrate a full rotation-aware tree
  with well-defined node ownership and lifetimes, test duplicate resolution
  after rotations, and audit tree APIs/callers. Keep hardening separate.

### NRS-030 — Explicit memory erasure requires compiler-visible stores

- **Location:** `src/core/ngx_string.c`, `ngx_explicit_memzero()`.
- **Evidence:** The original C function zeroes exactly `n` bytes with
  `ngx_memzero()` and follows the operation with `ngx_memory_barrier()`.
  Removing or moving the final writes during optimization can undermine the
  intended erasure contract even if byte-level tests pass.
- **Rust port:** `ngx_string_explicit_memzero.rs` uses volatile single-byte
  writes plus a `SeqCst` compiler fence. The narrow `unsafe` block is limited
  to pointers derived from exclusive mutable slice elements. In an `-O3`
  optimized LLVM IR smoke check, the volatile stores remain present; 8,192
  original C fixtures also check the visible cleared region and guard bytes.
- **Status:** Compiler/backend and integration review item, **not a confirmed
  reachable vulnerability**. This does not promise clearing copies in
  registers, swap, external allocations, or physical storage.
- **Action:** Recheck optimized generated machine code and compiler support
  on each target architecture, integrate with callers handling secrets,
  and audit copies and ownership after the full port.

### NRS-031 — Conditional memcpy diagnostics and nonoverlap caller contracts

- **Location:** `src/core/ngx_string.c`, `ngx_memcpy()` and the conditional
  `ngx_memcpy` / `ngx_cpymem` macros in `src/core/ngx_string.h`.
- **Evidence:** With nonzero `NGX_MEMCPY_LIMIT`, `ngx_memcpy()` logs an alert
  and calls `ngx_debug_point()` when `n` exceeds the configured limit, then
  calls standard `memcpy()` if the debug point returns. At zero limit, the
  header substitutes a void-valued `memcpy` macro with no logging. Like C
  `memcpy`, overlapping source and destination are outside its valid contract.
  A deployed debug point may terminate execution instead of returning.
- **Rust port:** `ngx_string_memcpy.rs` uses nonoverlapping safe Rust slices,
  validates lengths before mutation, and models the two compile modes with
  `None` or `Some(limit)`. An injected event callback records the alert then
  debug-point sequence; the adapter follows the returning-hook path. Its
  typed slice return is deliberately not a claim that the C macro returns a
  pointer. 8,192 differential fixtures exercise five C configurations.
- **Status:** Compatibility / caller-contract review, **not a confirmed
  reachable vulnerability**; abnormal debug-point side effects and actual
  NGINX logging integration are not covered by this stage.
- **Action:** After the complete port, audit callers and build flags,
  integrate NGINX logging/debug handling, review overlap assumptions and
  add target-platform / sanitizer tests before declaring full equivalence.

### NRS-032 — Pool allocation handles, C pointers, and platform alignment

- **Location:** `src/core/ngx_palloc.c`, `ngx_create_pool()`, `ngx_palloc_small()`,
  `ngx_palloc_block()`, and `ngx_palloc.h`.
- **Evidence:** Original C returns raw pointers within aligned pool blocks,
  including zero-size requests, and relies on object lifetime through reset
  or destruction. Small-block offsets and `failed`/`current` heuristics are
  sensitive to 64-bit ABI, page size, alignment and build flags.
- **Rust port:** The initial safe index/offset representation differentially
  checks 8,192 original C layout traces, but `Box<[u8]>` addresses do not
  guarantee the required physical 16-byte block alignment. The adapter does
  not expose an ABI-compatible raw pointer and omits large allocations,
  reset, destruction and cleanup. Therefore no drop-in equivalence is claimed.
- **Status:** Compatibility and future ownership audit, **not a confirmed
  reachable vulnerability**.
- **Action:** When integrating the complete allocator, prove address alignment,
  overlapping/zero-size allocation semantics, stable allocation lifetimes,
  cleanup and failure paths on target platforms; then run sanitizers/fuzzing.

### NRS-033 — Large pool record reuse and pointer-lifetime differences

- **Location:** `src/core/ngx_palloc.c`, `ngx_palloc_large()`,
  `ngx_pfree()` and `ngx_pcalloc()`.
- **Evidence:** The C allocator tracks separately allocated memory in
  `ngx_pool_large_t` records, reuses a NULL record found within the first
  five probes, and only frees pointers present in the large-record list.
  `ngx_pcalloc()` clears the entire returned memory region.
- **Rust port:** A typed handle with a generation counter preserves
  C-observable allocation/record metadata and freeing behavior on valid
  operation traces while rejecting stale handles after reuse. This is
  safer than C pointer equality but not binary ABI or raw-pointer parity.
  The backing buffers are initialized and target ABI alignment is not proven.
- **Status:** Lifecycle/compatibility review, **not a demonstrated
  reachable vulnerability**.
- **Action:** Port reset/destroy and cleanup, target-aligned allocations,
  injected failures and real ownership integration before claiming parity.

### NRS-034 — Pool aligned allocation requires real pointer alignment

- **Location:** `src/core/ngx_palloc.c`, `ngx_pmemalign()` and the
  platform-specific `ngx_memalign()` allocator.
- **Evidence:** The original C allocator uses `ngx_memalign(alignment, size)`,
  then adds a **new** `ngx_pool_large_t` record allocated in the small pool.
  POSIX alignment must be a power of two and a multiple of pointer size.
  A mere aligned byte offset inside an ordinarily allocated Rust buffer
  does not guarantee the requested physical pointer alignment.
- **Rust port:** `ngx_palloc_large.rs` adds an owned `AlignedMemory` backed
  by `std::alloc` with paired `Layout`/`dealloc`, and checks actual pointer
  alignment against original C fixtures for 8,192 valid/invalid mixed traces.
  The unsafe blocks are scoped to allocation, initialization, slice exposure
  and deallocation; no raw pointers escape the safe pool API. The adapter
  preserves fresh-record insertion rather than attempting record reuse.
- **Status:** Compatibility/platform lifecycle review, **not a demonstrated
  exploitable vulnerability**. Physical small-block ABI, failure injection,
  and alternate OS/allocator behavior are still unverified.
- **Action:** Validate on target platforms with sanitizers, implement injected
  failure paths and pool lifecycle, and check FFI/caller contracts before
  declaring the pool allocator a drop-in replacement.

### NRS-035 — Pool reset invalidates storage while retaining cleanup pointers

- **Location:** `src/core/ngx_palloc.c`, `ngx_reset_pool()` and
  `ngx_destroy_pool()`.
- **Evidence:** Original C reset frees all tracked large allocations, resets
  every small-block cursor to the full `ngx_pool_t` size, clears large-record
  and chain roots, but **does not clear the cleanup list** or invoke handlers.
  A subsequently reused pool may overwrite memory backing registered cleanup
  records. Destruction runs callbacks before freeing tracked large and small
  allocations. Caller lifetime and reset contracts must be audited.
- **Rust port:** Epoch-tagged small handles and monotonic large generations
  reject stale accesses after reset. `destroy(self)` consumes the pool and
  drops owned buffers. No cleanup handler registration is modeled, so the
  8,192 differential C traces are intentionally cleanup-free.
- **Status:** Caller-contract/lifetime review; **not a confirmed reachable
  exploit**. C-to-Rust physical pointer and cross-pool handle equivalence
  remain unverified.
- **Action:** Port cleanup registration/dispatch, test cleanup ordering and
  reset behavior, review callers for reset with registered cleanup pointers,
  and add sanitizers and lifetime tests before integration.
- **Update (2026-12-13):** Cleanup registration/dispatch is ported and
  tested. No in-tree `ngx_reset_pool` caller (http/stream geo) registers
  cleanups on the pool it resets, so the dangling-cleanup sequence is not
  reachable inside NGINX; the Rust wrapper keeps rejecting it. Third-party
  modules remain a caller-contract risk.

### NRS-036 — Cleanup callbacks, reset lifetime and file-system side effects

- **Location:** `src/core/ngx_palloc.c`, `ngx_pool_cleanup_add`,
  `ngx_pool_run_cleanup_file`, `ngx_pool_cleanup_file` and `ngx_pool_delete_file`.
- **Evidence:** Original NGINX holds cleanup entries in pool memory and
  invokes active callbacks in newest-first order on destroy. A file-close
  cleanup may be run early exactly once. `ngx_reset_pool` leaves cleanup
  pointers intact even while recycling their backing memory.
- **Rust port:** The typed `NgxCleanupPool` wrapper differentially checks
  8,192 original C traces using simulated close/unlink hooks. It explicitly
  forbids reset after any cleanup registration rather than claiming safe
  compatibility with potentially dangling original C pointers. Its event
  sink does not perform real OS I/O or support arbitrary C callbacks.
- **Status:** Compatibility/lifecycle and security-review item, **not a
  confirmed reachable exploit**.
- **Action:** Audit NGINX reset callers, design real file/FD ownership and
  callback APIs with exact-once semantics, inject OS/OOM failures, and run
  sanitizer and integration tests before claiming a drop-in port.
- **Update (2026-12-13):** Caller audit done — the only in-tree
  `ngx_reset_pool` callers (http and stream geo modules) never register
  cleanups on the reset pool. Native allocation failures are injected and
  differentially tested (`palloc_faults`, `palloc_cleanup_faults`); C
  verifiers run under ASan/UBSan. Real file/FD integration and a C ABI
  remain open, outside the `ngx_palloc.c` module completion.

### NRS-037 — Cross-pool typed handle collision in Rust allocation adapters

- **Location:** Rust `ngx_palloc.rs`, `ngx_palloc_large.rs` and
  `ngx_palloc_cleanup.rs` (safe handle APIs, not original C code).
- **Evidence:** Before this patch, separately created pools both began at
  small epoch 1 and large generation 1. Identical slot/offset/length fields
  allowed a valid handle issued by pool A to access or free B's memory when
  applied to B. Cleanup identifiers stored only a record index.
- **Rust port:** A never-reused process-local atomic pool identity is included
  in all three handle classes, verified before exposing mutable bytes,
  freeing large buffers or changing cleanup handlers. Unit tests exercise
  small, large, aligned and cleanup cross-pool collisions.
- **Status:** Confirmed logical isolation defect in the earlier Rust adapter,
  addressed in the safe typed-handle API here. No evidence of an exploitable
  issue in original NGINX C is claimed.
- **Action:** Continue checking forged public enum variants, external FFI
  pointers, concurrency and platform restrictions; identity is not an
  authorization primitive. Run the full C differential and Clippy gates.

### NRS-038 — Small-pool backing alignment and byte-view soundness

- **Location:** Rust `ngx_palloc.rs`; original C `ngx_create_pool`,
  `ngx_palloc_block` and aligned `ngx_palloc_small`.
- **Evidence:** `Box<[u8]>` guarantees alignment one by type; incidental
  allocator alignment is not a portable contract. Original NGINX pool blocks
  require 16-byte start alignment on the pinned Linux x86_64 target.
- **Rust port:** Replaces byte-owned small blocks with `Box<[u128]>` and
  requires `align_of::<u128>() >= 16` at compile time. Two narrowly scoped
  unsafe slice conversions expose initialized bytes within the original
  logical length, excluding rounded allocation padding. Tests exercise real
  addresses across growth and reset, including aligned request pointers.
- **Status:** Address alignment corrected for the pinned target; OOM
  injection is differentially tested (2026-12-13); complete C layout and FFI
  remain unverified. This is an
  integration/compatibility finding, not a confirmed exploitable issue.
- **Action:** Keep this target constraint explicit; audit pointer ownership,
  exact C structure layout and API compatibility before any raw-pointer bridge.

### NRS-039 — Empty needle makes `ngx_strnstr()` read past the needle terminator

- **Location:** `src/core/ngx_string.c:696-698`, `ngx_strnstr()`; in-tree
  caller `src/http/modules/ngx_http_fastcgi_module.c:1853`
  (`fastcgi_catch_stderr` patterns).
- **Evidence:** The function reads the first needle byte with `s2++` and then
  calls `ngx_strlen(s2)` without checking that byte. For an empty needle
  (`""`) `s2` already points past the terminating NUL, so `strlen` reads
  memory after the needle object until some later zero byte. Confirmed under
  AddressSanitizer with a 1-byte `malloc` holding `""`: heap-buffer-overflow,
  READ of size 1, 0 bytes after the region, from `ngx_string.c:698`.
  The search result itself is still NULL (a first byte of 0 can never match),
  so the defect is the over-read and the garbage `n`, not a wrong answer.
- **Reachability (not tested end to end):** `fastcgi_catch_stderr ""` would
  store an empty config string. Config words are allocated from `cf->pool`
  with a trailing NUL (`ngx_conf_file.c:772`, `:808`), so the over-read
  normally lands in adjacent pool memory and stays invisible; it can leave
  the pool block only if the word ends exactly at the block end. The value
  comes from the administrator's configuration, not from a client, and the
  scan runs on every FastCGI stderr record. Whether the config parser accepts
  an empty quoted argument here has not been run against a real nginx.
- **Rust port:** `ngx_string_search.rs` derives the needle from a bounded
  slice (`c_string`) and returns `None` for an empty needle without reading
  past it. The `string_search` fixture contains empty-needle rows; its C
  verifier passes because `rust/reference/common.h` gives every decoded
  buffer 16 NUL guard bytes, which keeps the C over-read inside the
  allocation. The guard is intentional and documented there.
- **Status:** Confirmed C out-of-object read for an empty needle; impact
  limited and configuration-only; **not a demonstrated exploit**.
- **Action:** After the port, run nginx with `fastcgi_catch_stderr ""` under
  ASan to settle reachability; consider rejecting empty patterns in the
  directive or guarding `ngx_strnstr()` for `*s2 == 0`. No C change now
  (policy: defer fixes).

### NRS-040 — Unchecked size arithmetic in `ngx_array`

- **Location:** `src/core/ngx_array.h` `ngx_array_init()` (`n * size`);
  `src/core/ngx_array.c` `ngx_array_push()` (`a->size * a->nalloc`,
  `2 * size`) and `ngx_array_push_n()` (`n * a->size`, `a->nelts + n`,
  `nalloc * a->size`).
- **Evidence:** None of these products or sums is checked. A wrapped size
  allocates a small region while `nalloc`/`nelts` describe a large one, and
  later element writes land outside the allocation. In-place growth also
  forms `p->d.last + size` before comparing it with `p->d.end`.
- **Reachability:** Arguments are mostly compile-time element sizes and
  small counts; counts derived from configuration (for example
  `passwords->nelts`, certificate lists) are bounded by parsing. No
  attacker-controlled path was identified; not audited exhaustively.
- **Rust port:** `ngx_array.rs` uses checked arithmetic and returns
  `NgxArrayError::Overflow` before allocating. Fixtures never overflow.
- **Status:** Caller-contract review item; **not a confirmed vulnerability**.
- **Action:** Audit callers with runtime counts after the port.

### NRS-041 — `ngx_array_push()` on a zero-capacity array writes outside its allocation

- **Location:** `src/core/ngx_array.c`, `ngx_array_push()`.
- **Evidence:** For `nalloc == 0` (array created with `n = 0`) that cannot
  grow in place, C computes `size = a->size * 0`, allocates
  `ngx_palloc(p, 0)`, keeps `a->nalloc *= 2` at 0, and still returns
  `elts + a->size * nelts` and increments `nelts`. Every later push sees
  `nelts != nalloc` and never grows again. Reproduced with the unmodified
  C: after two pushes `nalloc = 0`, `nelts = 2`, both elements lie past the
  pool cursor, so subsequent pool allocations overwrite them (and writes may
  run past the block end). The fixture generator crashed with
  `double free or corruption` on this sequence before it was excluded.
  `ngx_array_push_n()` handles `nalloc == 0` correctly
  (`2 * max(n, nalloc)`).
- **Reachability:** In-tree callers that pass a runtime count guard zero
  before pushing (`ngx_ssl_preserve_passwords` returns early for no
  passwords; the SSL certificate value arrays are created only when
  certificates exist). Not audited exhaustively; third-party modules can
  hit it with `ngx_array_create(pool, 0, size)` followed by `push`.
- **Rust port:** `NgxArray::push` refuses with
  `NgxArrayError::ZeroCapacityPush` instead of returning an out-of-bounds
  element; this differs from C only on the undefined sequence, which the
  fixtures exclude. A regression test covers it.
- **Status:** Confirmed latent memory-corruption on a C contract violation;
  **no in-tree trigger found**.
- **Action:** Audit all `ngx_array_create`/`ngx_array_init` callers with a
  runtime `n` after the port; consider treating `nalloc == 0` like
  `push_n` does. No C change now (policy: defer fixes).

### NRS-042 — `ngx_list` with zero capacity or overflowing sizes

- **Location:** `src/core/ngx_list.h` `ngx_list_init()` (`n * size`);
  `src/core/ngx_list.c` `ngx_list_push()` (`l->nalloc * l->size`).
- **Evidence:** Same class as NRS-040/041. For a list initialised with
  `n = 0`, the first push finds `last->nelts == nalloc` (0 == 0), links a new
  part with `ngx_palloc(pool, 0)` and returns its element 0 — outside the
  0-byte allocation — then sets `nelts = 1`. From then on `nelts` never
  equals `nalloc` again, so every further push returns the next element past
  the same 0-byte part and never allocates. The size products are unchecked
  and can wrap.
- **Reachability:** 21 in-tree `ngx_list_create`/`ngx_list_init` calls; all
  pass constants except `ngx_init_cycle()` (`open_files`, `shared_memory`),
  which falls back to 20 and 1 when the old list is empty, so `n` is never 0
  there. No in-tree trigger found; third-party modules can hit it.
- **Rust port:** `NgxList::push` refuses with
  `NgxListError::ZeroCapacityPush` and sizes use checked arithmetic
  (`NgxListError::Overflow`). The `list` fixture creates zero-capacity lists
  but never pushes onto them.
- **Status:** Latent memory corruption on a C contract violation; **no
  in-tree trigger found**.
- **Action:** Keep callers' `n > 0` invariant in mind when porting
  `ngx_cycle.c`; consider asserting `n > 0` in a later hardening pass.

### NRS-043 — `ngx_queue` macros have no structural checks

- **Location:** `src/core/ngx_queue.h` (`ngx_queue_remove`, `ngx_queue_add`,
  `ngx_queue_split`, `ngx_queue_insert_*`); `src/core/ngx_queue.c`
  (`ngx_queue_middle`, `ngx_queue_sort`).
- **Evidence:** The macros rewire links unconditionally:
  - without `NGX_DEBUG`, `ngx_queue_remove(x)` leaves `x->prev/next`
    pointing at its former neighbours, so a second remove of `x` is silent
    while those neighbours are still adjacent, but rewires the wrong nodes
    once they have changed (with `NGX_DEBUG` the links are NULL and a second
    remove crashes instead);
  - inserting a node that is still linked elsewhere detaches nothing and
    leaves two queues sharing it;
  - `ngx_queue_add(h, n)` with an empty `n` keeps `h` correct but sets
    `n->prev` to `h`'s last element, so `n` stops being a valid empty queue
    (harmless inside `ngx_queue_sort`, whose `tail` is a discarded local);
  - `ngx_queue_middle` and `ngx_queue_sort` walk until they reach the head
    and never terminate on a malformed cycle.
- **Rust port:** `ngx_queue.rs` reproduces these link updates exactly on an
  index arena (no memory unsafety: every link is a valid index), so the
  same logical corruption and non-termination are possible there. The
  `queue` fixture only uses well-formed queues.
- **Status:** Caller-contract item for every module that embeds queues
  (timers, connection reuse, caches); **not a vulnerability by itself**.
- **Action:** When porting callers, audit double-remove and re-insert paths;
  consider a checked queue type in a later hardening pass.

### NRS-044 — `ngx_hash_init()` divides by zero for small bucket sizes without live names

- **Location:** `src/core/ngx_hash.c` `ngx_hash_init()`:
  `bucket_size = hinit->bucket_size - sizeof(void *);`
  `start = nelts / (bucket_size / (2 * sizeof(void *)));`
- **Evidence:** The per-name check `bucket_size < NGX_HASH_ELT_SIZE + 8`
  only runs for names with data. When every `key.data` is NULL (or
  `nelts == 0`) and `hinit->bucket_size` is 8..23, `bucket_size / 16` is 0
  and the division traps. Values 0..7 wrap the unsigned subtraction instead
  and continue normally.
- **Reachability:** Every in-tree caller passes 64, `ngx_cacheline_size` or
  a configured `*_hash_bucket_size` that is aligned up to the cache line
  (`ngx_align(..., ngx_cacheline_size)`), so the value is 0 or a multiple
  of 64. No in-tree trigger found.
- **Rust port:** `ngx_hash_init` returns `NgxHashError::DivisionByZero`.
  The `hash` fixture never generates 8..23 but covers the wrapping 0 and 7.
- **Status:** Latent crash on a caller-contract violation; **no in-tree
  trigger found**.
- **Action:** Keep the alignment invariant when porting config handlers.

### NRS-045 — `ngx_hash_wildcard_init()` wraps a length for duplicate dot-free names

- **Location:** `src/core/ngx_hash.c` `ngx_hash_wildcard_init()`:
  `next_name->key.len = names[i].key.len - dot_len;`
- **Evidence:** When the first name of a group has no dot (`dot == 0`,
  `dot_len = len + 1`) and a later name is an exact duplicate
  (`names[i].key.len == len`), neither break condition fires and the
  subtraction wraps to `SIZE_MAX`; the recursive call then scans and hashes
  far past the name.
- **Reachability:** The names come from `ngx_hash_add_key`, which rejects
  duplicates with `NGX_BUSY`; no in-tree path passes duplicates.
- **Rust port:** returns `NgxHashError::DuplicateWildcardName`; data values
  that are not multiples of 4 (which C would misread as tag bits) return
  `NgxHashError::MisalignedValue`.
- **Status:** Caller-contract item; **no in-tree trigger found**.
- **Action:** Keep the `ngx_hash_add_key` invariant when porting callers.

## Review state and workflow

- All findings are **recorded / deferred**; none is labeled a confirmed exploitable vulnerability.
- No security-driven source changes are authorized by this document.
- When a new suspicious pattern is found, append a stable `NRS-###` entry with
  C source path, function, evidence, Rust behavior (if already ported), degree
  of verification, and post-port action.
- On completion of the full port, triage all entries into: confirmed issue,
  compatibility quirk, intentionally preserved behavior, or false alarm.
- Before changing behavior, establish baseline differential, sanitizer and
  fuzz tests; separately document intentional behavior changes.
