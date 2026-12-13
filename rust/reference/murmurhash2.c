/*
 * REF-FIXTURE: murmurhash2.tsv
 * REF-SOURCES: src/core/ngx_murmurhash.c
 *
 * Columns: input hex | ngx_murmur_hash2 (%08x).
 */

#include <ngx_config.h>
#include <ngx_core.h>

#include "common.h"


int
main(int argc, char **argv)
{
    ref_t    r;
    u_char  *p;
    size_t   n;
    char     buf[16];

    ref_open(&r, argc, argv);

    while (ref_next(&r)) {
        ref_fields(&r, 2);
        p = ref_unhex(&r, r.f[0], &n);
        snprintf(buf, sizeof(buf), "%08x", ngx_murmur_hash2(p, n));
        ref_eq(&r, "murmurhash2", r.f[1], buf);
        free(p);
    }

    return ref_close(&r);
}
