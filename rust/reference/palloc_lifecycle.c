/*
 * REF-FIXTURE: palloc_lifecycle.tsv
 * REF-SOURCES: src/core/ngx_palloc.c src/os/unix/ngx_alloc.c
 * REF-LDFLAGS: -Wl,--wrap=free
 *
 * Columns: pool size | trace (A, N, C, M, F and R operations, see
 *          palloc_trace.h) | pool->max | block count | current block |
 *          operation outputs | block states | large record states |
 *          reset count | free() calls made by ngx_pfree(), ngx_reset_pool()
 *          and the final ngx_destroy_pool().
 * No cleanup handlers are registered in this fixture.
 */

#include <ngx_config.h>
#include <ngx_core.h>

#include "common.h"
#include "stubs.h"
#include "palloc_common.h"
#include "palloc_trace.h"


int
main(int argc, char **argv)
{
    static char   out[MAX_OPS * 32];

    ref_t        r;
    ngx_pool_t  *pool;
    size_t       resets;

    ref_stubs_init();
    ref_palloc_init();
    ref_open(&r, argc, argv);

    while (ref_next(&r)) {
        ref_fields(&r, 10);
        pool = ref_create_pool(&r, (size_t) ref_u64(&r, r.f[0], 10));

        ref_frees = 0;
        resets = ref_run_trace(&r, pool, r.f[1], out);

        ref_eq(&r, "operations", r.f[5], out);
        ref_check_pool(&r, pool, r.f[2], r.f[3], r.f[4], r.f[6], r.f[7]);
        ref_eq_i64(&r, "resets", r.f[8], (long long) resets);

        ref_count_frees = 1;
        ngx_destroy_pool(pool);
        ref_count_frees = 0;

        ref_eq_i64(&r, "free calls", r.f[9], (long long) ref_frees);
    }

    return ref_close(&r);
}
