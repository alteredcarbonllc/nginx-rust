/*
 * REF-FIXTURE: hash.tsv
 * REF-SOURCES: src/core/ngx_hash.c src/core/ngx_string.c src/core/ngx_palloc.c src/os/unix/ngx_alloc.c
 * REF-LDFLAGS: -Wl,--wrap=free -Wl,--wrap=posix_memalign -Wl,--wrap=malloc
 *
 * ngx_hash_init and ngx_hash_find on a real pool with numbered native
 * allocation failures (palloc_faults.h; the temporary ngx_alloc'ed "test"
 * array is a native call too). Generator (--generate) and verifier.
 * ngx_cacheline_size is fixed at 64 (NGX_CPU_CACHE_LINE on x86_64).
 *
 * Bucket layout is recorded relative to the cacheline-aligned start of the
 * element region, because ngx_hash_init aligns the real pointer
 * (ngx_align_ptr) and the padding before it depends on the address.
 * Padding bytes are never written by C, so only the walk is compared.
 *
 * Columns:
 *   1 pool size | 2 fault set | 3 max_size | 4 bucket_size |
 *   5 hinit->hash NULL (1: allocated with a wildcard header) or caller-owned
 *     (0) | 6 names "<key_hash>:<hex|N for NULL data|- empty>:<value>" (";")
 *   | 7 queries "<key>:<hex>" (";") | 8 ngx_create_pool "OK"/"NULL" |
 *   9 ngx_hash_init "OK"/"ERR" | 10 log events (",": "max", "bucket_large",
 *     "bucket", "optimal", "alloc"; "-") | 11 hash size | 12 allocations
 *     "<header>|<buckets>|<region>" (region "S<block>" or "L<slot>") |
 *   13 buckets: per bucket "-" or "<off>:<len>:<value>:<name hex>+...+T<off>"
 *     (";") | 14 lookups (values, 0 = NULL) | 15..19 pool max, block count,
 *     current block, block states, large states | 20 native calls.
 * Columns 9..19 are "-" when ngx_create_pool fails; 11..14 when init fails.
 *
 * bucket_size 8..23 is never generated: when no name has data, ngx_hash_init
 * computes nelts / ((bucket_size - 8) / 16) and divides by zero (NRS-044).
 */

#include <ngx_config.h>
#include <ngx_core.h>

#include "common.h"

#define REF_CUSTOM_LOG
#include "stubs.h"
#include "palloc_common.h"
#include "palloc_trace.h"
#include "palloc_faults.h"


#define ROWS       4096
#define MAX_NAMES  160
#define MAX_KEY    200
#define MAX_Q      64
#define LINE       (1 << 20)


static char    events[256];
static char   *ev;


void
ngx_log_error_core(ngx_uint_t level, ngx_log_t *log, ngx_err_t err,
    const char *fmt, ...)
{
    const char  *tag;

    if (strstr(fmt, "could not build optimal")) {
        tag = "optimal";
    } else if (strstr(fmt, "too large")) {
        tag = "bucket_large";
    } else if (strstr(fmt, "_bucket_size")) {
        tag = "bucket";
    } else if (strstr(fmt, "_max_size")) {
        tag = "max";
    } else {
        tag = "alloc";
    }

    if (ev - events < (ptrdiff_t) sizeof(events) - 16) {
        ev += sprintf(ev, "%s%s", ev == events ? "" : ",", tag);
    }
}


typedef struct {
    ngx_uint_t  hash;
    u_char      data[MAX_KEY];
    size_t      len;
    int         null;
    uintptr_t   value;
} name_t;


static name_t          names[MAX_NAMES];
static size_t          nnames;
static ngx_hash_key_t  keys[MAX_NAMES];
static name_t          queries[MAX_Q];
static size_t          nqueries;


static void
parse_list(ref_t *r, char *s, name_t *out, size_t *n, size_t max, int vals)
{
    char    *items[MAX_NAMES], *p[4];
    size_t   k, i, np;
    u_char  *b;

    *n = 0;

    if (strcmp(s, "-") == 0) {
        return;
    }

    k = ref_split(s, ';', items, MAX_NAMES);

    if (k > max) {
        ref_die(r, "too many items");
    }

    for (i = 0; i < k; i++) {
        np = ref_split(items[i], ':', p, 4);

        if (np != (size_t) (vals ? 3 : 2)) {
            ref_die(r, "bad item");
        }

        out[i].hash = (ngx_uint_t) ref_u64(r, p[0], 10);
        out[i].null = strcmp(p[1], "N") == 0;
        out[i].len = 0;

        if (!out[i].null) {
            b = ref_unhex_dash(r, p[1], &out[i].len);

            if (out[i].len > MAX_KEY) {
                ref_die(r, "key too long");
            }

            memcpy(out[i].data, b, out[i].len);
            free(b);
        }

        out[i].value = vals ? (uintptr_t) ref_u64(r, p[2], 10) : 0;
    }

    *n = k;
}


typedef struct {
    char             create[8];
    char             init[8];
    char             events[256];
    char             size[24];
    char             allocs[256];
    char            *buckets;
    char             lookups[MAX_Q * 24];
    ref_pool_desc_t  d;
    char             calls[24];
} result_t;


/*
 * The aligned element region starts less than 64 bytes after the raw
 * ngx_palloc() result: "S<block>" when that is inside a pool block,
 * otherwise "L<slot>" for the large record whose buffer starts there.
 */

static void
region_kind(ngx_pool_t *pool, u_char *p, char *out)
{
    static ngx_pool_large_t  *large[REF_MAX_LARGE];
    size_t                    nl, i;
    ngx_pool_t               *b;

    i = 0;

    for (b = pool; b; b = b->d.next, i++) {
        if (p >= (u_char *) b && p <= b->d.end) {
            sprintf(out, "S%zu", i);
            return;
        }
    }

    nl = ref_large(pool, large);

    for (i = 0; i < nl; i++) {
        if (large[i]->alloc && p >= (u_char *) large[i]->alloc
            && p < (u_char *) large[i]->alloc + 64)
        {
            sprintf(out, "L%zu", i);
            return;
        }
    }

    strcpy(out, "?");
}


static void
run(size_t pool_size, ngx_uint_t max_size, ngx_uint_t bucket_size,
    int hash_null, result_t *res)
{
    static ngx_hash_t  own;

    ngx_pool_t        *pool;
    ngx_hash_init_t    hinit;
    ngx_hash_elt_t    *elt;
    u_char            *base, *p;
    size_t             i, k, j;
    char              *o, hdr[64], bkt[64], reg[64];
    void              *v;

    ev = events;
    *ev = '\0';

    pool = ref_create_pool_faulty(pool_size);

    if (pool == NULL) {
        strcpy(res->create, "NULL");
        strcpy(res->init, "-");
        strcpy(res->events, events[0] ? events : "-");
        strcpy(res->size, "-");
        strcpy(res->allocs, "-");
        strcpy(res->buckets, "-");
        strcpy(res->lookups, "-");
        strcpy(res->d.max, "-");
        strcpy(res->d.blocks, "-");
        strcpy(res->d.current, "-");
        strcpy(res->d.states, "-");
        strcpy(res->d.large, "-");
        sprintf(res->calls, "%llu", (unsigned long long) ref_os_calls);
        return;
    }

    strcpy(res->create, "OK");

    for (i = 0; i < nnames; i++) {
        keys[i].key.data = names[i].null ? NULL : names[i].data;
        keys[i].key.len = names[i].len;
        keys[i].key_hash = names[i].hash;
        keys[i].value = (void *) names[i].value;
    }

    ngx_memzero(&own, sizeof(own));
    ngx_memzero(&hinit, sizeof(hinit));
    hinit.hash = hash_null ? NULL : &own;
    hinit.key = ngx_hash_key_lc;
    hinit.max_size = max_size;
    hinit.bucket_size = bucket_size;
    hinit.name = "test_hash";
    hinit.pool = pool;
    hinit.temp_pool = NULL;

    ref_count_allocs = 1;
    k = (size_t) ngx_hash_init(&hinit, keys, nnames);
    ref_count_allocs = 0;

    strcpy(res->init, k == NGX_OK ? "OK" : "ERR");
    strcpy(res->events, events[0] ? events : "-");

    if (k != NGX_OK) {
        strcpy(res->size, "-");
        strcpy(res->allocs, "-");
        strcpy(res->buckets, "-");
        strcpy(res->lookups, "-");

    } else {
        sprintf(res->size, "%lu", (unsigned long) hinit.hash->size);

        base = NULL;

        for (i = 0; i < hinit.hash->size; i++) {
            if (hinit.hash->buckets[i]) {
                base = (u_char *) hinit.hash->buckets[i];
                break;
            }
        }

        if (hash_null) {
            ref_render(pool, hinit.hash, hdr);
            strcpy(bkt, "+24");

        } else {
            strcpy(hdr, "-");
            ref_render(pool, hinit.hash->buckets, bkt);
        }

        if (base) {
            if (((uintptr_t) base) % 64) {
                fprintf(stderr, "element region not cacheline aligned\n");
                exit(2);
            }

            region_kind(pool, base, reg);

        } else {
            strcpy(reg, "-");
        }

        sprintf(res->allocs, "%s|%s|%s", hdr, bkt, reg);

        o = res->buckets;

        for (i = 0; i < hinit.hash->size; i++) {
            if (i) {
                *o++ = ';';
            }

            elt = hinit.hash->buckets[i];

            if (elt == NULL) {
                *o++ = '-';
                continue;
            }

            while (elt->value) {
                o += sprintf(o, "%lu:%u:%lu:",
                             (unsigned long) ((u_char *) elt - base),
                             (unsigned) elt->len,
                             (unsigned long) (uintptr_t) elt->value);

                if (elt->len == 0) {
                    *o++ = '-';
                }

                for (j = 0; j < elt->len; j++) {
                    o += sprintf(o, "%02x", elt->name[j]);
                }

                *o++ = '+';

                p = ngx_align_ptr(&elt->name[0] + elt->len, sizeof(void *));
                elt = (ngx_hash_elt_t *) p;
            }

            o += sprintf(o, "T%lu", (unsigned long) ((u_char *) elt - base));
        }

        *o = '\0';

        o = res->lookups;

        for (i = 0; i < nqueries; i++) {
            v = ngx_hash_find(hinit.hash, queries[i].hash, queries[i].data,
                              queries[i].len);
            o += sprintf(o, "%s%lu", i ? "," : "",
                         (unsigned long) (uintptr_t) v);
        }

        if (nqueries == 0) {
            strcpy(res->lookups, "-");
        }
    }

    ref_describe_pool(pool, &res->d);
    sprintf(res->calls, "%llu", (unsigned long long) ref_os_calls);
    ngx_destroy_pool(pool);
}


static void
format_list(name_t *list, size_t n, int vals, char *out)
{
    size_t  i, j;

    if (n == 0) {
        strcpy(out, "-");
        return;
    }

    for (i = 0; i < n; i++) {
        out += sprintf(out, "%s%llu:", i ? ";" : "",
                       (unsigned long long) list[i].hash);

        if (list[i].null) {
            *out++ = 'N';

        } else if (list[i].len == 0) {
            *out++ = '-';

        } else {
            for (j = 0; j < list[i].len; j++) {
                out += sprintf(out, "%02x", list[i].data[j]);
            }
        }

        if (vals) {
            out += sprintf(out, ":%lu", (unsigned long) list[i].value);
        }

        *out = '\0';
    }
}


static void
generate(void)
{
    static const size_t  pool_sizes[] = { 128, 256, 512, 1024, 4096, 16384 };
    /* 0 and 7 wrap bucket_size - sizeof(void *); 8..23 are excluded: with
     * no live names C divides by zero (NRS-044) */
    static const size_t  bucket_sizes[] = {
        0, 7, 32, 48, 64, 96, 128, 256, 512, 4096, 65472, 65473
    };
    static const char    letters[] = "abcAB-.0";
    static char          nl[LINE], ql[LINE];
    static result_t      res;

    size_t      row, i, j, len, big, pool_size;
    ngx_uint_t  max_size, bucket_size;
    int         hash_null;
    char        faults[256];

    res.buckets = malloc(LINE);

    for (row = 0; row < ROWS; row++) {
        big = ref_rand_below(64) == 0;
        nnames = big ? 101 + ref_rand_below(60) : ref_rand_below(40);

        for (i = 0; i < nnames; i++) {
            len = ref_rand_below(40) == 0 ? 40 + ref_rand_below(MAX_KEY - 40)
                                          : ref_rand_below(12);

            for (j = 0; j < len; j++) {
                names[i].data[j] = (u_char) letters[ref_rand_below(8)];
            }

            names[i].len = len;
            names[i].null = ref_rand_below(20) == 0;
            names[i].value = ref_rand_below(30) == 0 ? 0 : i + 1;
            names[i].hash = ref_rand_below(4) == 0
                            ? (ngx_uint_t) ref_rand_below(8)
                            : ngx_hash_key_lc(names[i].data, len);
        }

        nqueries = ref_rand_below(MAX_Q / 2);

        for (i = 0; i < nqueries; i++) {
            j = nnames ? ref_rand_below(nnames) : 0;

            if (nnames && ref_rand_below(4)) {
                queries[i] = names[j];
                queries[i].null = 0;

                if (ref_rand_below(3)) {
                    /* the table stores lowercase names; keep the hash */
                    ngx_strlow(queries[i].data, names[j].data, names[j].len);
                }

            } else {
                queries[i].len = ref_rand_below(6);

                for (len = 0; len < queries[i].len; len++) {
                    queries[i].data[len] = (u_char) letters[ref_rand_below(8)];
                }

                queries[i].hash = ngx_hash_key(queries[i].data,
                                               queries[i].len);
                queries[i].null = 0;
            }
        }

        if (big) {
            max_size = 10001 + ref_rand_below(2000);

        } else {
            switch (ref_rand_below(12)) {
            case 0:  max_size = 0; break;
            case 1:  max_size = 1 + ref_rand_below(3); break;
            default: max_size = 1 + ref_rand_below(ref_rand_below(2)
                                                   ? 64 : 1024);
            }
        }

        bucket_size = bucket_sizes[ref_rand_below(sizeof(bucket_sizes)
                                                  / sizeof(bucket_sizes[0]))];
        hash_null = (int) ref_rand_below(2);

        ref_faults_pick(2, 7, 1);
        ref_faults_format(faults);

        pool_size = pool_sizes[ref_rand_below(6)];
        run(pool_size, max_size, bucket_size, hash_null, &res);

        format_list(names, nnames, 1, nl);
        format_list(queries, nqueries, 0, ql);

        printf("%zu\t%s\t%lu\t%lu\t%d\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t"
               "%s\t%s\t%s\t%s\t%s\t%s\n",
               pool_size, faults, (unsigned long) max_size,
               (unsigned long) bucket_size, hash_null, nl, ql, res.create,
               res.init, res.events, res.size, res.allocs, res.buckets,
               res.lookups, res.d.max, res.d.blocks, res.d.current,
               res.d.states, res.d.large, res.calls);
    }
}


int
main(int argc, char **argv)
{
    static result_t  res;

    ref_t  r;

    ref_stubs_init();
    ref_palloc_init();
    ngx_cacheline_size = 64;
    res.buckets = malloc(LINE);

    if (argc == 2 && strcmp(argv[1], "--generate") == 0) {
        generate();
        return 0;
    }

    ref_open(&r, argc, argv);

    while (ref_next(&r)) {
        ref_fields(&r, 20);
        ref_faults_parse(&r, r.f[1]);
        parse_list(&r, r.f[5], names, &nnames, MAX_NAMES, 1);
        parse_list(&r, r.f[6], queries, &nqueries, MAX_Q, 0);

        run((size_t) ref_u64(&r, r.f[0], 10),
            (ngx_uint_t) ref_u64(&r, r.f[2], 10),
            (ngx_uint_t) ref_u64(&r, r.f[3], 10),
            strcmp(r.f[4], "1") == 0, &res);

        ref_eq(&r, "ngx_create_pool", r.f[7], res.create);
        ref_eq(&r, "ngx_hash_init", r.f[8], res.init);
        ref_eq(&r, "log events", r.f[9], res.events);
        ref_eq(&r, "hash size", r.f[10], res.size);
        ref_eq(&r, "allocations", r.f[11], res.allocs);
        ref_eq(&r, "buckets", r.f[12], res.buckets);
        ref_eq(&r, "lookups", r.f[13], res.lookups);
        ref_eq(&r, "pool max", r.f[14], res.d.max);
        ref_eq(&r, "block count", r.f[15], res.d.blocks);
        ref_eq(&r, "current block", r.f[16], res.d.current);
        ref_eq(&r, "block states", r.f[17], res.d.states);
        ref_eq(&r, "large states", r.f[18], res.d.large);
        ref_eq(&r, "native allocation calls", r.f[19], res.calls);
    }

    return ref_close(&r);
}
