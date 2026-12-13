/*
 * REF-FIXTURE: palloc_cleanup_faults.tsv
 * REF-SOURCES: src/core/ngx_palloc.c src/os/unix/ngx_alloc.c
 * REF-LDFLAGS: -Wl,--wrap=free -Wl,--wrap=posix_memalign -Wl,--wrap=malloc
 *
 * Native allocation failures inside ngx_pool_cleanup_add() (node and data
 * allocation, small or large) mixed with ngx_palloc(), with the unmodified
 * ngx_palloc.c (see palloc_faults.h). Generator (--generate) and verifier.
 *
 * Trace: "P:<n>" ngx_palloc -> "S<b>:<off>" | "L<slot>" | "NULL";
 *        "U:<size>" ngx_pool_cleanup_add -> "<node>/<data>" ("-" data for
 *        size 0) | "NULL". Handlers stay NULL; no reset in these traces.
 *
 * Columns: pool size | fault set | trace | ngx_create_pool "OK"/"NULL" |
 *          outputs | pool->max | block count | current block |
 *          block states | large states | registered cleanup nodes |
 *          native allocation calls.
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
#define MAX_LEN  (MAX_OPS * 40)


static const size_t  pool_sizes[] = {
    112, 128, 160, 200, 256, 384, 512, 1024, 2048, 4096
};


typedef struct {
    char             create[8];
    char             out[MAX_LEN];
    ref_pool_desc_t  d;
    char             cleanups[24];
    char             calls[24];
} result_t;


static void
step(ngx_pool_t *pool, char kind, size_t n, char *tok)
{
    ngx_pool_cleanup_t  *c;
    void                *p;
    char                 data[64];

    ref_count_allocs = 1;

    if (kind == 'P') {
        p = ngx_palloc(pool, n);
        ref_count_allocs = 0;

        if (p == NULL) {
            strcpy(tok, "NULL");

        } else {
            ref_render(pool, p, tok);
        }

        return;
    }

    c = ngx_pool_cleanup_add(pool, n);
    ref_count_allocs = 0;

    if (c == NULL) {
        strcpy(tok, "NULL");
        return;
    }

    ref_render(pool, c, tok);

    if (c->data) {
        ref_render(pool, c->data, data);

    } else {
        strcpy(data, "-");
    }

    sprintf(tok + strlen(tok), "/%s", data);
}


static void
finish(ngx_pool_t *pool, result_t *res)
{
    ngx_pool_cleanup_t  *c;
    size_t               n;

    sprintf(res->calls, "%llu", (unsigned long long) ref_os_calls);

    if (pool == NULL) {
        strcpy(res->create, "NULL");
        strcpy(res->out, "-");
        strcpy(res->d.max, "-");
        strcpy(res->d.blocks, "-");
        strcpy(res->d.current, "-");
        strcpy(res->d.states, "-");
        strcpy(res->d.large, "-");
        strcpy(res->cleanups, "-");
        return;
    }

    strcpy(res->create, "OK");
    ref_describe_pool(pool, &res->d);

    n = 0;

    for (c = pool->cleanup; c; c = c->next) {
        n++;
    }

    sprintf(res->cleanups, "%zu", n);
    ngx_destroy_pool(pool);
}


static void
generate(void)
{
    static char   trace[MAX_LEN], tok[64];

    ngx_pool_t   *pool;
    result_t      res;
    size_t        row, nops, i, size, n;
    char         *t, *o, faults[256], kind;

    for (row = 0; row < ROWS; row++) {
        size = pool_sizes[ref_rand_below(sizeof(pool_sizes)
                                         / sizeof(pool_sizes[0]))];
        nops = 1 + ref_rand_below(20);
        ref_faults_pick(3, nops + 2, 1);
        ref_faults_format(faults);

        pool = ref_create_pool_faulty(size);
        t = trace;
        o = res.out;

        for (i = 0; i < nops; i++) {
            kind = ref_rand_below(5) < 2 ? 'P' : 'U';
            n = ref_rand_below(5);

            if (n == 0) {
                n = (kind == 'U') ? 0 : ref_rand_below(64);

            } else if (n == 1 && pool) {
                n = pool->max + 1 + ref_rand_below(6000);

            } else {
                n = ref_rand_below(pool ? pool->max + 1 : 64);
            }

            t += sprintf(t, "%s%c:%zu", i ? "," : "", kind, n);

            if (pool) {
                step(pool, kind, n, tok);
                o += sprintf(o, "%s%s", i ? "," : "", tok);
            }
        }

        finish(pool, &res);

        printf("%zu\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\n", size,
               faults, trace, res.create, res.out, res.d.max, res.d.blocks,
               res.d.current, res.d.states, res.d.large, res.cleanups,
               res.calls);
    }
}


int
main(int argc, char **argv)
{
    static char      *ops[MAX_OPS];
    static char       tok[64];
    static result_t   res;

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

        if (pool) {
            nops = ref_split(r.f[2], ',', ops, MAX_OPS);
            o = res.out;

            for (i = 0; i < nops; i++) {
                if ((ops[i][0] != 'P' && ops[i][0] != 'U') || ops[i][1] != ':') {
                    ref_die(&r, "bad operation '%s'", ops[i]);
                }

                step(pool, ops[i][0], (size_t) ref_u64(&r, ops[i] + 2, 10),
                     tok);
                o += sprintf(o, "%s%s", i ? "," : "", tok);
            }
        }

        finish(pool, &res);

        ref_eq(&r, "ngx_create_pool", r.f[3], res.create);
        ref_eq(&r, "operations", r.f[4], res.out);
        ref_eq(&r, "pool max", r.f[5], res.d.max);
        ref_eq(&r, "block count", r.f[6], res.d.blocks);
        ref_eq(&r, "current block", r.f[7], res.d.current);
        ref_eq(&r, "block states", r.f[8], res.d.states);
        ref_eq(&r, "large states", r.f[9], res.d.large);
        ref_eq(&r, "cleanup nodes", r.f[10], res.cleanups);
        ref_eq(&r, "native allocation calls", r.f[11], res.calls);
    }

    return ref_close(&r);
}
