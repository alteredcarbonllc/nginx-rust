/*
 * REF-FIXTURE: palloc_faults.tsv
 * REF-SOURCES: src/core/ngx_palloc.c src/os/unix/ngx_alloc.c
 * REF-LDFLAGS: -Wl,--wrap=free -Wl,--wrap=posix_memalign -Wl,--wrap=malloc
 *
 * Native allocation failures in ngx_create_pool, ngx_palloc_block,
 * ngx_palloc_large (buffer and record), ngx_pmemalign (buffer and record)
 * and ngx_pcalloc, with the unmodified ngx_palloc.c (see palloc_faults.h).
 * This program is both the generator (--generate) and the verifier.
 *
 * Columns: pool size | fault set | trace (A/N/C/M/F/R, see palloc_trace.h;
 *          any NULL result is "NULL") | ngx_create_pool "OK"/"NULL" |
 *          outputs | pool->max | block count | current block |
 *          block states | large states | native allocation calls.
 * When ngx_create_pool fails, columns 5..10 are "-" and the call count 1.
 *
 * Generated traces free only allocations made since the last reset and
 * never free the same allocation twice: a stale C pointer could equal a
 * newer malloc() result, which depends on the C allocator, not on NGINX.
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
    112, 128, 160, 200, 256, 384, 512, 1024, 2048, 4096, 8192
};

static const size_t  alignments[] = {
    8, 16, 32, 64, 128, 256, 4096, 0, 4, 24
};


typedef struct {
    char             create[8];
    char             out[MAX_LEN];
    ref_pool_desc_t  d;
    char             calls[24];
} result_t;


static void
finish(ngx_pool_t *pool, result_t *res)
{
    sprintf(res->calls, "%llu", (unsigned long long) ref_os_calls);

    if (pool == NULL) {
        strcpy(res->create, "NULL");
        strcpy(res->out, "-");
        strcpy(res->d.max, "-");
        strcpy(res->d.blocks, "-");
        strcpy(res->d.current, "-");
        strcpy(res->d.states, "-");
        strcpy(res->d.large, "-");
        return;
    }

    strcpy(res->create, "OK");
    ref_describe_pool(pool, &res->d);
    ngx_destroy_pool(pool);
}


static size_t
pick_size(size_t max)
{
    if (ref_rand_below(10) < 3) {
        return max + 1 + ref_rand_below(9000);
    }

    return ref_rand_below(max + 1);
}


static void
generate(void)
{
    static void  *refs[MAX_OPS];
    static char   trace[MAX_LEN], op[64], tok[64];
    static size_t live[MAX_OPS];

    ref_t         r;
    ngx_pool_t   *pool;
    result_t      res;
    size_t        row, nops, i, size, nlive, k, j;
    char         *t, *o, faults[256];
    int           kind;

    memset(&r, 0, sizeof(r));
    r.path = "generator";
    ref_trace_null_token = "NULL";

    for (row = 0; row < ROWS; row++) {
        size = pool_sizes[ref_rand_below(sizeof(pool_sizes)
                                         / sizeof(pool_sizes[0]))];
        nops = 1 + ref_rand_below(24);
        ref_faults_pick(3, 2 * nops + 2, 1);
        ref_faults_format(faults);

        pool = ref_create_pool_faulty(size);
        t = trace;
        o = res.out;
        *t = '\0';
        nlive = 0;

        for (i = 0; pool && i < nops; i++) {
            kind = (int) ref_rand_below(100);

            if (kind >= 64 && kind < 84 && nlive == 0) {
                kind = 0;
            }

            if (kind >= 84 && ref_rand_below(3)) {
                kind = 0;
            }

            if (kind < 22) {
                sprintf(op, "A:%zu", pick_size(pool->max));

            } else if (kind < 36) {
                sprintf(op, "N:%zu", pick_size(pool->max));

            } else if (kind < 50) {
                sprintf(op, "C:%zu", pick_size(pool->max));

            } else if (kind < 64) {
                sprintf(op, "M:%zu:%zu",
                        alignments[ref_rand_below(sizeof(alignments)
                                                  / sizeof(alignments[0]))],
                        ref_rand_below(5000));

            } else if (kind < 84) {
                k = ref_rand_below(nlive);
                sprintf(op, "F:%zu", live[k]);
                live[k] = live[--nlive];

            } else {
                strcpy(op, "R");
            }

            t += sprintf(t, "%s%s", i ? "," : "", op);

            if (ref_trace_step(&r, pool, op, i, refs, tok)) {
                nlive = 0;
            }

            if (refs[i]) {
                live[nlive++] = i;
            }

            o += sprintf(o, "%s%s", i ? "," : "", tok);
        }

        if (pool == NULL) {
            /* the trace is still written, but never runs */
            for (j = 0; j < nops; j++) {
                t += sprintf(t, "%sA:%zu", j ? "," : "", ref_rand_below(64));
            }
        }

        finish(pool, &res);

        printf("%zu\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\n", size, faults,
               trace, res.create, res.out, res.d.max, res.d.blocks,
               res.d.current, res.d.states, res.d.large, res.calls);
    }
}


int
main(int argc, char **argv)
{
    static result_t  res;

    ref_t        r;
    ngx_pool_t  *pool;

    ref_stubs_init();
    ref_palloc_init();

    if (argc == 2 && strcmp(argv[1], "--generate") == 0) {
        generate();
        return 0;
    }

    ref_trace_null_token = "NULL";
    ref_open(&r, argc, argv);

    while (ref_next(&r)) {
        ref_fields(&r, 11);
        ref_faults_parse(&r, r.f[1]);

        pool = ref_create_pool_faulty((size_t) ref_u64(&r, r.f[0], 10));

        if (pool) {
            ref_run_trace(&r, pool, r.f[2], res.out);
        }

        finish(pool, &res);

        ref_eq(&r, "ngx_create_pool", r.f[3], res.create);
        ref_eq(&r, "operations", r.f[4], res.out);
        ref_eq(&r, "pool max", r.f[5], res.d.max);
        ref_eq(&r, "block count", r.f[6], res.d.blocks);
        ref_eq(&r, "current block", r.f[7], res.d.current);
        ref_eq(&r, "block states", r.f[8], res.d.states);
        ref_eq(&r, "large states", r.f[9], res.d.large);
        ref_eq(&r, "native allocation calls", r.f[10], res.calls);
    }

    return ref_close(&r);
}
