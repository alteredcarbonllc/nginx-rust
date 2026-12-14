/*
 * REF-FIXTURE: string_pstrdup_pool.tsv
 * REF-SOURCES: src/core/ngx_string.c src/core/ngx_palloc.c src/os/unix/ngx_alloc.c
 * REF-LDFLAGS: -Wl,--wrap=free -Wl,--wrap=posix_memalign -Wl,--wrap=malloc
 *
 * ngx_pstrdup() on a real pool (the unmodified ngx_pnalloc path, small and
 * large), interleaved with ngx_palloc and numbered native allocation
 * failures (palloc_faults.h). Generator (--generate) and verifier.
 *
 * Trace:
 *   S:<hex>  ngx_pstrdup of that string ("-" = empty) -> "<slot>" | "NULL"
 *   A:<n>    ngx_palloc, filled with 0x39             -> "<slot>" | "NULL"
 * Allocations render as in palloc_common.h.
 *
 * Columns: pool size | fault set | trace | ngx_create_pool "OK"/"NULL" |
 *          outputs | duplicates still equal to their sources at the end
 *          ("<ok>/<total>") | pool->max | block count | current block |
 *          block states | large states | native allocation calls.
 * When ngx_create_pool fails, columns 5..11 are "-" and the call count 1.
 */

#include <ngx_config.h>
#include <ngx_core.h>

#include "common.h"
#include "stubs.h"
#include "palloc_common.h"
#include "palloc_trace.h"
#include "palloc_faults.h"


#define ROWS     4096
#define MAX_DUP  64
#define MAX_STR  600
#define MAX_LEN  (MAX_OPS * 64 + MAX_DUP * MAX_STR * 2)


static const size_t  pool_sizes[] = {
    112, 128, 160, 200, 256, 384, 512, 1024, 2048, 4096
};


typedef struct {
    u_char  *src;
    u_char  *dup;
    size_t   len;
} dup_t;


typedef struct {
    char             create[8];
    char             out[MAX_OPS * 32];
    char             dups[32];
    ref_pool_desc_t  d;
    char             calls[24];
} result_t;


static dup_t   dups[MAX_DUP];
static size_t  ndups;


static void
step(ref_t *r, ngx_pool_t *pool, char *op, char *tok)
{
    ngx_str_t  s;
    size_t     n;
    u_char    *p;

    if (op[0] == 'S' && op[1] == ':') {
        if (ndups == MAX_DUP) {
            ref_die(r, "too many duplicates");
        }

        s.data = ref_unhex_dash(r, op + 2, &s.len);

        ref_count_allocs = 1;
        p = ngx_pstrdup(pool, &s);
        ref_count_allocs = 0;

        if (p == NULL) {
            free(s.data);
            strcpy(tok, "NULL");
            return;
        }

        dups[ndups].src = s.data;
        dups[ndups].dup = p;
        dups[ndups].len = s.len;
        ndups++;

        ref_render(pool, p, tok);
        return;
    }

    if (op[0] == 'A' && op[1] == ':') {
        n = (size_t) ref_u64(r, op + 2, 10);
        ref_count_allocs = 1;
        p = ngx_palloc(pool, n);
        ref_count_allocs = 0;

        if (p == NULL) {
            strcpy(tok, "NULL");

        } else {
            memset(p, 0x39, n);
            ref_render(pool, p, tok);
        }

        return;
    }

    ref_die(r, "bad operation '%s'", op);
}


static void
finish(ngx_pool_t *pool, result_t *res)
{
    size_t  i, ok;

    sprintf(res->calls, "%llu", (unsigned long long) ref_os_calls);

    if (pool == NULL) {
        strcpy(res->create, "NULL");
        strcpy(res->out, "-");
        strcpy(res->dups, "-");
        strcpy(res->d.max, "-");
        strcpy(res->d.blocks, "-");
        strcpy(res->d.current, "-");
        strcpy(res->d.states, "-");
        strcpy(res->d.large, "-");
        return;
    }

    strcpy(res->create, "OK");
    ok = 0;

    for (i = 0; i < ndups; i++) {
        if (memcmp(dups[i].src, dups[i].dup, dups[i].len) == 0) {
            ok++;
        }

        free(dups[i].src);
    }

    sprintf(res->dups, "%zu/%zu", ok, ndups);
    ref_describe_pool(pool, &res->d);
    ngx_destroy_pool(pool);
}


static void
generate(void)
{
    static char   trace[MAX_LEN], op[MAX_STR * 2 + 8], buf[MAX_STR * 2 + 8];
    static char   tok[64];

    ngx_pool_t   *pool;
    result_t      res;
    size_t        row, nops, i, size, len, k;
    char         *t, *o, faults[256];
    ref_t         r;

    memset(&r, 0, sizeof(r));
    r.path = "generator";

    for (row = 0; row < ROWS; row++) {
        size = pool_sizes[ref_rand_below(sizeof(pool_sizes)
                                         / sizeof(pool_sizes[0]))];
        nops = 1 + ref_rand_below(20);
        ref_faults_pick(2, nops + 2, 1);
        ref_faults_format(faults);

        pool = ref_create_pool_faulty(size);
        ndups = 0;
        t = trace;
        o = res.out;

        for (i = 0; i < nops; i++) {
            if (ref_rand_below(10) < 7) {
                k = ref_rand_below(10);
                /* long strings exceed pool->max for pools up to 512 */
                len = (k == 0) ? 0
                      : (k < 9) ? 1 + ref_rand_below(60)
                      : 200 + ref_rand_below(MAX_STR - 200);

                strcpy(op, "S:");

                if (len == 0) {
                    strcat(op, "-");

                } else {
                    for (k = 0; k < len; k++) {
                        sprintf(op + 2 + 2 * k, "%02x",
                                (unsigned) ref_rand_below(256));
                    }
                }

            } else {
                sprintf(op, "A:%zu", ref_rand_below(10) < 2
                                     ? 4096 + ref_rand_below(4000)
                                     : ref_rand_below(200));
            }

            t += sprintf(t, "%s%s", i ? "," : "", op);

            if (pool) {
                strcpy(buf, op);
                step(&r, pool, buf, tok);
                o += sprintf(o, "%s%s", i ? "," : "", tok);
            }
        }

        finish(pool, &res);

        printf("%zu\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\n", size,
               faults, trace, res.create, res.out, res.dups, res.d.max,
               res.d.blocks, res.d.current, res.d.states, res.d.large,
               res.calls);
    }
}


int
main(int argc, char **argv)
{
    static char     *ops[MAX_OPS];
    static char      tok[64];
    static result_t  res;

    ref_t        r;
    ngx_pool_t  *pool;
    size_t       nops, i;
    char        *o;

    ref_stubs_init();
    ref_palloc_init();

    if (argc == 2 && strcmp(argv[1], "--generate") == 0) {
        generate();
        return 0;
    }

    ref_open(&r, argc, argv);

    while (ref_next(&r)) {
        ref_fields(&r, 12);
        ref_faults_parse(&r, r.f[1]);

        pool = ref_create_pool_faulty((size_t) ref_u64(&r, r.f[0], 10));
        ndups = 0;

        if (pool) {
            nops = ref_split(r.f[2], ',', ops, MAX_OPS);
            o = res.out;

            for (i = 0; i < nops; i++) {
                step(&r, pool, ops[i], tok);
                o += sprintf(o, "%s%s", i ? "," : "", tok);
            }
        }

        finish(pool, &res);

        ref_eq(&r, "ngx_create_pool", r.f[3], res.create);
        ref_eq(&r, "operations", r.f[4], res.out);
        ref_eq(&r, "duplicates intact", r.f[5], res.dups);
        ref_eq(&r, "pool max", r.f[6], res.d.max);
        ref_eq(&r, "block count", r.f[7], res.d.blocks);
        ref_eq(&r, "current block", r.f[8], res.d.current);
        ref_eq(&r, "block states", r.f[9], res.d.states);
        ref_eq(&r, "large states", r.f[10], res.d.large);
        ref_eq(&r, "native allocation calls", r.f[11], res.calls);
    }

    return ref_close(&r);
}
