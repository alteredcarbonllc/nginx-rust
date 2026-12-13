/*
 * REF-FIXTURE: palloc_small.tsv
 * REF-SOURCES: src/core/ngx_palloc.c src/os/unix/ngx_alloc.c
 *
 * Columns: pool size | trace ("A:<n>" ngx_palloc, "N:<n>" ngx_pnalloc) |
 *          pool->max | block count | current block |
 *          allocation slots ("<block>:<offset>") | block states.
 * See palloc_common.h for the notation.
 */

#include <ngx_config.h>
#include <ngx_core.h>

#include "common.h"
#include "stubs.h"
#include "palloc_common.h"


#define MAX_OPS  4096


int
main(int argc, char **argv)
{
    static char  *ops[MAX_OPS];
    static char   out[MAX_OPS * 24];

    ref_t        r;
    ngx_pool_t  *pool;
    size_t       nops, i, n;
    void        *p;
    char        *o, slot[64];

    ref_stubs_init();
    ref_palloc_init();
    ref_open(&r, argc, argv);

    while (ref_next(&r)) {
        ref_fields(&r, 7);
        pool = ref_create_pool(&r, (size_t) ref_u64(&r, r.f[0], 10));
        nops = ref_split(r.f[1], ',', ops, MAX_OPS);
        o = out;

        for (i = 0; i < nops; i++) {
            if (ops[i][0] == '\0' || ops[i][1] != ':') {
                ref_die(&r, "bad operation '%s'", ops[i]);
            }

            n = (size_t) ref_u64(&r, ops[i] + 2, 10);

            switch (ops[i][0]) {
            case 'A': p = ngx_palloc(pool, n); break;
            case 'N': p = ngx_pnalloc(pool, n); break;
            default:  ref_die(&r, "bad operation '%s'", ops[i]); p = NULL;
            }

            if (p == NULL) {
                ref_die(&r, "allocation failed");
            }

            ref_touch(&r, p, n, 0);
            ref_render(pool, p, slot);

            /* this fixture predates large allocations: "S" is implied */
            o += sprintf(o, "%s%s", i ? "," : "",
                         slot[0] == 'S' ? slot + 1 : slot);
        }

        ref_eq(&r, "allocation slots", r.f[5], out);
        ref_check_pool(&r, pool, r.f[2], r.f[3], r.f[4], r.f[6], "-");

        ngx_destroy_pool(pool);
    }

    return ref_close(&r);
}
