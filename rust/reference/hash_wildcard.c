/*
 * REF-FIXTURE: hash_wildcard.tsv
 * REF-SOURCES: src/core/ngx_hash.c src/core/ngx_string.c src/core/ngx_array.c src/core/ngx_palloc.c src/os/unix/ngx_alloc.c
 * REF-LDFLAGS: -Wl,--wrap=free -Wl,--wrap=posix_memalign -Wl,--wrap=malloc
 *
 * ngx_hash_wildcard_init for leading ("*.x", ".x") and trailing ("x.*")
 * wildcards, then ngx_hash_find_wc_head, ngx_hash_find_wc_tail and
 * ngx_hash_find_combined (with an exact ngx_hash_init table), as
 * ngx_http.c builds server-name hashes. Generator (--generate) and verifier.
 * ngx_cacheline_size is 64.
 *
 * Names are stored the way ngx_hash_add_key stores them:
 *   "*.example.com" -> "com.example."   ".example.com" -> "com.example"
 *   "www.example.*" -> "www.example"
 * conflicting pairs are left out (ngx_hash_add_key returns NGX_BUSY), and
 * each list is sorted with ngx_dns_strcmp as ngx_http_cmp_dns_wildcards does.
 * Data values are id * 4 (pointer-aligned, so the two tag bits are free).
 *
 * Pools: mode "shared" uses one pool as hinit->pool and hinit->temp_pool,
 * so the numbered native calls (palloc_faults.h) are one sequence; mode
 * "split" uses two pools without faults and reports the sum of calls.
 *
 * Columns:
 *   1 mode | 2 pool size | 3 fault set | 4 max_size | 5 bucket_size |
 *   6 exact names | 7 head names | 8 tail names (each "<hex>:<id>", ";";
 *   "-") | 9 queries (hex, ";") | 10 create "OK"/"NULL" |
 *   11 results "<exact>,<head>,<tail>" ("OK"/"ERR"/"-") | 12 log events |
 *   13 head dump | 14 tail dump | 15 lookups "<head>/<tail>/<combined>" ids
 *   (",") | 16..20 main pool max, blocks, current, states, large |
 *   21 temp pool states ("-" in shared mode) | 22 native calls.
 *
 * A dump is "{<header slot>|v<value id>|<size>|<buckets>}" with each bucket
 * "-" or its elements "<off>:<name hex>=<value>" ("+") and "T<off>"; a value
 * is "d<id>" (tag 00), "d<id>/1" (tag 01) or "w2<dump>"/"w3<dump>" for a
 * nested wildcard hash. Offsets are from the cacheline-aligned region.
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
#define MAX_NAMES  48
#define MAX_Q      32
#define NAME_LEN   48
#define LINE       (1 << 20)


static char   events[512];
static char  *ev;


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
    u_char  data[NAME_LEN];
    size_t  len;
    size_t  id;
} item_t;


static item_t  exact[MAX_NAMES], head[MAX_NAMES], tail[MAX_NAMES];
static size_t  nexact, nhead, ntail;
static item_t  queries[MAX_Q];
static size_t  nqueries;


static void
hexs(const u_char *p, size_t n, char *out)
{
    ref_tohex_dash(p, n, out);
}


static char *
dump(ngx_pool_t *pool, ngx_hash_wildcard_t *w, char *o)
{
    ngx_hash_elt_t  *elt;
    u_char          *base, *p;
    uintptr_t        v;
    size_t           i;
    char             slot[64], nm[2 * NAME_LEN + 2];

    ref_render(pool, w, slot);
    o += sprintf(o, "{%s|v%lu|%lu|", slot,
                 (unsigned long) ((uintptr_t) w->value / 4),
                 (unsigned long) w->hash.size);

    base = NULL;

    for (i = 0; i < w->hash.size; i++) {
        if (w->hash.buckets[i]) {
            base = (u_char *) w->hash.buckets[i];
            break;
        }
    }

    for (i = 0; i < w->hash.size; i++) {
        if (i) {
            *o++ = ';';
        }

        elt = w->hash.buckets[i];

        if (elt == NULL) {
            *o++ = '-';
            continue;
        }

        while (elt->value) {
            hexs(elt->name, elt->len, nm);
            o += sprintf(o, "%lu:%s=", (unsigned long) ((u_char *) elt - base),
                         nm);
            v = (uintptr_t) elt->value;

            if (v & 2) {
                o += sprintf(o, "w%lu", (unsigned long) (v & 3));
                o = dump(pool, (ngx_hash_wildcard_t *) (v & ~(uintptr_t) 3),
                         o);

            } else {
                o += sprintf(o, "d%lu%s", (unsigned long) (v / 4),
                             (v & 1) ? "/1" : "");
            }

            *o++ = '+';
            p = ngx_align_ptr(&elt->name[0] + elt->len, sizeof(void *));
            elt = (ngx_hash_elt_t *) p;
        }

        o += sprintf(o, "T%lu", (unsigned long) ((u_char *) elt - base));
    }

    *o++ = '}';
    *o = '\0';

    return o;
}


typedef struct {
    char             create[8];
    char             results[32];
    char             events[512];
    char            *head;
    char            *tail;
    char             lookups[MAX_Q * 40];
    ref_pool_desc_t  d;
    char             temp[REF_MAX_BLOCKS * 24];
    char             calls[24];
} result_t;


static result_t  res;      /* head/tail buffers are allocated in main() */


static ngx_int_t
build(ngx_hash_init_t *h, ngx_hash_wildcard_t **out, item_t *items, size_t n,
    int wildcard)
{
    static ngx_hash_key_t  keys[MAX_NAMES];
    size_t                 i;
    ngx_int_t              rc;

    for (i = 0; i < n; i++) {
        keys[i].key.data = items[i].data;
        keys[i].key.len = items[i].len;
        keys[i].key_hash = ngx_hash_key_lc(items[i].data, items[i].len);
        keys[i].value = (void *) (uintptr_t) (items[i].id * 4);
    }

    h->hash = NULL;
    ref_count_allocs = 1;
    rc = wildcard ? ngx_hash_wildcard_init(h, keys, n)
                  : ngx_hash_init(h, keys, n);
    ref_count_allocs = 0;
    *out = (ngx_hash_wildcard_t *) h->hash;

    return rc;
}


static void
run(int split, size_t pool_size, ngx_uint_t max_size, ngx_uint_t bucket_size,
    result_t *res)
{
    ngx_pool_t           *pool, *temp;
    ngx_hash_init_t       h;
    ngx_hash_wildcard_t  *we, *wh, *wt;
    ngx_hash_combined_t   comb;
    ngx_int_t             re, rh, rt;
    ref_pool_desc_t       td;
    size_t                i;
    uintptr_t             a, b, c;
    ngx_uint_t            key;
    char                 *o;
    unsigned long long    calls;

    ev = events;
    *ev = '\0';

    pool = ref_create_pool_faulty(pool_size);
    calls = ref_os_calls;
    temp = NULL;

    if (pool && split) {
        temp = ref_create_pool_faulty(pool_size);
        calls += ref_os_calls;
    }

    if (pool == NULL || (split && temp == NULL)) {
        strcpy(res->create, "NULL");
        strcpy(res->results, "-");
        strcpy(res->events, events[0] ? events : "-");
        strcpy(res->head, "-");
        strcpy(res->tail, "-");
        strcpy(res->lookups, "-");
        strcpy(res->d.max, "-");
        strcpy(res->d.blocks, "-");
        strcpy(res->d.current, "-");
        strcpy(res->d.states, "-");
        strcpy(res->d.large, "-");
        strcpy(res->temp, "-");
        sprintf(res->calls, "%llu", calls);

        if (pool) {
            ngx_destroy_pool(pool);
        }

        return;
    }

    if (!split) {
        temp = pool;
    }

    strcpy(res->create, "OK");

    ngx_memzero(&h, sizeof(h));
    h.key = ngx_hash_key_lc;
    h.max_size = max_size;
    h.bucket_size = bucket_size;
    h.name = "server_names_hash";
    h.pool = pool;
    h.temp_pool = temp;

    /* split mode counts both pools' calls through the global counter */
    ref_os_calls = calls;

    re = build(&h, &we, exact, nexact, 0);
    rh = (re == NGX_OK) ? build(&h, &wh, head, nhead, 1) : NGX_ABORT;
    rt = (rh == NGX_OK) ? build(&h, &wt, tail, ntail, 1) : NGX_ABORT;

    sprintf(res->results, "%s,%s,%s",
            re == NGX_OK ? "OK" : "ERR",
            rh == NGX_OK ? "OK" : rh == NGX_ABORT ? "-" : "ERR",
            rt == NGX_OK ? "OK" : rt == NGX_ABORT ? "-" : "ERR");
    strcpy(res->events, events[0] ? events : "-");

    if (rt == NGX_OK) {
        dump(pool, wh, res->head);
        dump(pool, wt, res->tail);

        comb.hash = we->hash;
        comb.wc_head = wh;
        comb.wc_tail = wt;

        o = res->lookups;

        for (i = 0; i < nqueries; i++) {
            key = ngx_hash_key_lc(queries[i].data, queries[i].len);
            a = (uintptr_t) ngx_hash_find_wc_head(wh, queries[i].data,
                                                  queries[i].len);
            b = (uintptr_t) ngx_hash_find_wc_tail(wt, queries[i].data,
                                                  queries[i].len);
            c = (uintptr_t) ngx_hash_find_combined(&comb, key, queries[i].data,
                                                   queries[i].len);
            o += sprintf(o, "%s%lu/%lu/%lu", i ? "," : "",
                         (unsigned long) (a / 4), (unsigned long) (b / 4),
                         (unsigned long) (c / 4));
        }

        if (nqueries == 0) {
            strcpy(res->lookups, "-");
        }

    } else {
        strcpy(res->head, "-");
        strcpy(res->tail, "-");
        strcpy(res->lookups, "-");
    }

    ref_describe_pool(pool, &res->d);

    if (split) {
        ref_describe_pool(temp, &td);
        strcpy(res->temp, td.states);
        ngx_destroy_pool(temp);

    } else {
        strcpy(res->temp, "-");
    }

    sprintf(res->calls, "%llu", (unsigned long long) ref_os_calls);
    ngx_destroy_pool(pool);
}


/* -------- generator -------- */

static const char  *labels[] = { "a", "b", "www", "com", "org", "x" };


static int
cmp_dns(const void *one, const void *two)
{
    const item_t  *a = one, *b = two;

    return (int) ngx_dns_strcmp((u_char *) a->data, (u_char *) b->data);
}


static size_t
random_domain(char *out)
{
    size_t  depth, i, n;

    depth = 1 + ref_rand_below(3);
    n = 0;

    for (i = 0; i < depth; i++) {
        n += sprintf(out + n, "%s%s", i ? "." : "", labels[ref_rand_below(6)]);
    }

    return n;
}


/* reversed labels, as ngx_hash_add_key stores leading wildcards */
static size_t
reverse_labels(const char *d, size_t n, u_char *out)
{
    size_t  i, end, k;

    k = 0;
    end = n;

    for (i = n; i > 0; i--) {
        if (d[i - 1] == '.') {
            memcpy(out + k, d + i, end - i);
            k += end - i;
            out[k++] = '.';
            end = i - 1;
        }
    }

    memcpy(out + k, d, end);
    k += end;

    return k;
}


static int
seen(item_t *list, size_t n, const char *d, size_t dn)
{
    size_t  i;

    for (i = 0; i < n; i++) {
        if (list[i].len == dn && memcmp(list[i].data, d, dn) == 0) {
            return 1;
        }
    }

    return 0;
}


static void
format(item_t *list, size_t n, char *out)
{
    size_t  i;
    char    nm[2 * NAME_LEN + 2];

    if (n == 0) {
        strcpy(out, "-");
        return;
    }

    for (i = 0; i < n; i++) {
        hexs(list[i].data, list[i].len, nm);
        out += sprintf(out, "%s%s:%zu", i ? ";" : "", nm, list[i].id);
    }
}


static void
generate(void)
{
    static const size_t  pool_sizes[] = { 128, 512, 1024, 4096 };
    static const size_t  bucket_sizes[] = { 64, 128, 256, 4096 };
    static item_t        heads_seen[MAX_NAMES], tails_seen[MAX_NAMES];
    static char          l1[LINE / 8], l2[LINE / 8], l3[LINE / 8], l4[LINE / 8];

    char        d[NAME_LEN], faults[256];
    size_t      row, i, n, dn, id, nhs, nts, pool_size;
    ngx_uint_t  max_size, bucket_size;
    int         split, kind;

    for (row = 0; row < ROWS; row++) {
        nexact = nhead = ntail = nhs = nts = 0;
        n = ref_rand_below(MAX_NAMES / 2);
        id = 1;

        for (i = 0; i < n; i++) {
            dn = random_domain(d);
            kind = (int) ref_rand_below(4);

            if (kind == 0) {                    /* exact "a.com" */
                if (!seen(exact, nexact, d, dn)) {
                    memcpy(exact[nexact].data, d, dn);
                    exact[nexact].len = dn;
                    exact[nexact++].id = id++;
                }

            } else if (kind < 3) {              /* "*.d" or ".d" */
                if (seen(heads_seen, nhs, d, dn)) {
                    continue;                   /* NGX_BUSY */
                }

                memcpy(heads_seen[nhs].data, d, dn);
                heads_seen[nhs++].len = dn;

                head[nhead].len = reverse_labels(d, dn, head[nhead].data);

                if (kind == 1) {                /* "*.d": trailing dot */
                    head[nhead].data[head[nhead].len++] = '.';
                }

                head[nhead].data[head[nhead].len] = '\0';
                head[nhead++].id = id++;

            } else {                            /* "d.*" */
                if (seen(tails_seen, nts, d, dn)) {
                    continue;
                }

                memcpy(tails_seen[nts].data, d, dn);
                tails_seen[nts++].len = dn;
                memcpy(tail[ntail].data, d, dn);
                tail[ntail].len = dn;
                tail[ntail].data[dn] = '\0';
                tail[ntail++].id = id++;
            }
        }

        qsort(head, nhead, sizeof(item_t), cmp_dns);
        qsort(tail, ntail, sizeof(item_t), cmp_dns);

        nqueries = ref_rand_below(MAX_Q);

        for (i = 0; i < nqueries; i++) {
            dn = random_domain(d);

            if (ref_rand_below(3) == 0) {
                dn += sprintf(d + dn, ".%s", labels[ref_rand_below(6)]);
            }

            memcpy(queries[i].data, d, dn);
            queries[i].len = dn;
        }

        split = (int) ref_rand_below(4) == 0;

        if (split) {
            ref_nfaults = 0;
            ref_os_calls = 0;

        } else {
            ref_faults_pick(2, 12, 1);
        }

        ref_faults_format(faults);

        max_size = ref_rand_below(5) == 0 ? 1 + ref_rand_below(4)
                                          : 64 + ref_rand_below(512);
        bucket_size = bucket_sizes[ref_rand_below(4)];
        pool_size = pool_sizes[ref_rand_below(4)];

        run(split, pool_size, max_size, bucket_size, &res);

        format(exact, nexact, l1);
        format(head, nhead, l2);
        format(tail, ntail, l3);

        if (nqueries == 0) {
            strcpy(l4, "-");

        } else {
            char  *o = l4, nm[2 * NAME_LEN + 2];

            for (i = 0; i < nqueries; i++) {
                hexs(queries[i].data, queries[i].len, nm);
                o += sprintf(o, "%s%s", i ? ";" : "", nm);
            }
        }

        printf("%s\t%zu\t%s\t%lu\t%lu\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t"
               "%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\n",
               split ? "split" : "shared", pool_size, faults,
               (unsigned long) max_size, (unsigned long) bucket_size,
               l1, l2, l3, l4, res.create, res.results, res.events, res.head,
               res.tail, res.lookups, res.d.max, res.d.blocks, res.d.current,
               res.d.states, res.d.large, res.temp, res.calls);
    }
}


static void
parse(ref_t *r, char *s, item_t *list, size_t *n, int ids)
{
    char    *items[MAX_NAMES], *p[2];
    size_t   k, i, len;
    u_char  *b;

    *n = 0;

    if (strcmp(s, "-") == 0) {
        return;
    }

    k = ref_split(s, ';', items, MAX_NAMES);

    for (i = 0; i < k; i++) {
        if (ids) {
            if (ref_split(items[i], ':', p, 2) != 2) {
                ref_die(r, "bad name");
            }

        } else {
            p[0] = items[i];
            p[1] = NULL;
        }

        b = ref_unhex_dash(r, p[0], &len);

        if (len >= NAME_LEN) {
            ref_die(r, "name too long");
        }

        memcpy(list[i].data, b, len);
        list[i].data[len] = '\0';
        list[i].len = len;
        list[i].id = ids ? (size_t) ref_u64(r, p[1], 10) : 0;
        free(b);
    }

    *n = k;
}


int
main(int argc, char **argv)
{
    ref_t  r;

    ref_stubs_init();
    ref_palloc_init();
    ngx_cacheline_size = 64;
    res.head = malloc(LINE);
    res.tail = malloc(LINE);

    if (argc == 2 && strcmp(argv[1], "--generate") == 0) {
        generate();
        return 0;
    }

    ref_open(&r, argc, argv);

    while (ref_next(&r)) {
        ref_fields(&r, 22);
        ref_faults_parse(&r, r.f[2]);
        parse(&r, r.f[5], exact, &nexact, 1);
        parse(&r, r.f[6], head, &nhead, 1);
        parse(&r, r.f[7], tail, &ntail, 1);
        parse(&r, r.f[8], queries, &nqueries, 0);

        run(strcmp(r.f[0], "split") == 0, (size_t) ref_u64(&r, r.f[1], 10),
            (ngx_uint_t) ref_u64(&r, r.f[3], 10),
            (ngx_uint_t) ref_u64(&r, r.f[4], 10), &res);

        ref_eq(&r, "create", r.f[9], res.create);
        ref_eq(&r, "results", r.f[10], res.results);
        ref_eq(&r, "log events", r.f[11], res.events);
        ref_eq(&r, "head dump", r.f[12], res.head);
        ref_eq(&r, "tail dump", r.f[13], res.tail);
        ref_eq(&r, "lookups", r.f[14], res.lookups);
        ref_eq(&r, "pool max", r.f[15], res.d.max);
        ref_eq(&r, "block count", r.f[16], res.d.blocks);
        ref_eq(&r, "current block", r.f[17], res.d.current);
        ref_eq(&r, "block states", r.f[18], res.d.states);
        ref_eq(&r, "large states", r.f[19], res.d.large);
        ref_eq(&r, "temp pool states", r.f[20], res.temp);
        ref_eq(&r, "native allocation calls", r.f[21], res.calls);
    }

    return ref_close(&r);
}
