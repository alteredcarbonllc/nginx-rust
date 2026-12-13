/*
 * Native allocation fault injection for the ngx_palloc.c verifiers.
 *
 * With -Wl,--wrap=posix_memalign -Wl,--wrap=malloc, every native allocation
 * the NGINX pool code makes (ngx_memalign() -> posix_memalign(),
 * ngx_alloc() -> malloc()) is numbered from 0 per pool, starting with
 * ngx_create_pool(). Calls whose number is in the fault set fail
 * (ENOMEM / NULL) without allocating. Only calls made while
 * ref_count_allocs is set are numbered; the verifier's own allocations are
 * never affected.
 *
 * Fault sets are written as "-" (none) or ascending "i;j;k".
 * Generation uses a fixed-seed xorshift64* sequence.
 */

#ifndef REF_PALLOC_FAULTS_H
#define REF_PALLOC_FAULTS_H


#define REF_MAX_FAULTS  16


static uint64_t  ref_faults[REF_MAX_FAULTS];
static size_t    ref_nfaults;
static uint64_t  ref_os_calls;


int __real_posix_memalign(void **memptr, size_t alignment, size_t size);
void *__real_malloc(size_t size);


static int
ref_fault_now(void)
{
    uint64_t  idx;
    size_t    i;

    idx = ref_os_calls++;

    for (i = 0; i < ref_nfaults; i++) {
        if (ref_faults[i] == idx) {
            return 1;
        }
    }

    return 0;
}


int
__wrap_posix_memalign(void **memptr, size_t alignment, size_t size)
{
    if (ref_count_allocs && ref_fault_now()) {
        return ENOMEM;
    }

    return __real_posix_memalign(memptr, alignment, size);
}


void *
__wrap_malloc(size_t size)
{
    if (ref_count_allocs && ref_fault_now()) {
        errno = ENOMEM;
        return NULL;
    }

    return __real_malloc(size);
}


static void
ref_faults_parse(ref_t *r, const char *s)
{
    char  buf[256], *part, *save;

    ref_nfaults = 0;
    ref_os_calls = 0;

    if (strcmp(s, "-") == 0) {
        return;
    }

    if (strlen(s) >= sizeof(buf)) {
        ref_die(r, "fault set too long");
    }

    strcpy(buf, s);

    for (part = strtok_r(buf, ";", &save);
         part;
         part = strtok_r(NULL, ";", &save))
    {
        if (ref_nfaults == REF_MAX_FAULTS) {
            ref_die(r, "too many faults");
        }

        ref_faults[ref_nfaults++] = ref_u64(r, part, 10);
    }
}


static void
ref_faults_format(char *out)
{
    size_t  i;

    if (ref_nfaults == 0) {
        strcpy(out, "-");
        return;
    }

    for (i = 0; i < ref_nfaults; i++) {
        out += sprintf(out, "%s%llu", i ? ";" : "",
                       (unsigned long long) ref_faults[i]);
    }
}


/* Picks up to max distinct ascending fault numbers below limit. */

static uint64_t  ref_rng_state = 0x6e67696e78727573ULL;   /* "nginxrus" */


static uint64_t
ref_rand(void)
{
    uint64_t  x;

    x = ref_rng_state;
    x ^= x >> 12;
    x ^= x << 25;
    x ^= x >> 27;
    ref_rng_state = x;

    return x * 0x2545f4914f6cdd1dULL;
}


static size_t
ref_rand_below(size_t n)
{
    return n ? (size_t) (ref_rand() % n) : 0;
}


static void
ref_faults_pick(size_t max, uint64_t limit, int allow_create)
{
    uint64_t  v, t;
    size_t    want, i, j;

    ref_nfaults = 0;
    ref_os_calls = 0;
    want = ref_rand_below(max + 1);

    while (ref_nfaults < want) {
        v = 1 + ref_rand_below(limit);

        if (allow_create && ref_rand_below(48) == 0) {
            v = 0;
        }

        for (i = 0; i < ref_nfaults; i++) {
            if (ref_faults[i] == v) {
                break;
            }
        }

        if (i == ref_nfaults) {
            ref_faults[ref_nfaults++] = v;
        }
    }

    for (i = 1; i < ref_nfaults; i++) {
        for (j = i; j > 0 && ref_faults[j - 1] > ref_faults[j]; j--) {
            t = ref_faults[j];
            ref_faults[j] = ref_faults[j - 1];
            ref_faults[j - 1] = t;
        }
    }
}


static ngx_pool_t *
ref_create_pool_faulty(size_t size)
{
    ngx_pool_t  *pool;

    ref_os_calls = 0;
    ref_count_allocs = 1;
    pool = ngx_create_pool(size, &ref_pool_log);
    ref_count_allocs = 0;

    return pool;
}


#endif /* REF_PALLOC_FAULTS_H */
