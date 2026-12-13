/*
 * REF-FIXTURE: palloc_memalign.tsv
 * REF-SOURCES: src/core/ngx_palloc.c src/os/unix/ngx_alloc.c
 * REF-LDFLAGS: -Wl,--wrap=free
 *
 * Columns: pool size | trace (A, N, C, M and F operations, see palloc_trace.h) |
 *          pool->max | block count | current block | operation outputs |
 *          block states | large record states (see palloc_common.h).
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

    ref_stubs_init();
    ref_palloc_init();
    ref_open(&r, argc, argv);

    while (ref_next(&r)) {
        ref_fields(&r, 8);
        pool = ref_create_pool(&r, (size_t) ref_u64(&r, r.f[0], 10));

        ref_run_trace(&r, pool, r.f[1], out);

        ref_eq(&r, "operations", r.f[5], out);
        ref_check_pool(&r, pool, r.f[2], r.f[3], r.f[4], r.f[6], r.f[7]);

        ngx_destroy_pool(pool);
    }

    return ref_close(&r);
}
