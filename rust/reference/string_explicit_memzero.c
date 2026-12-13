/*
 * REF-FIXTURE: string_explicit_memzero.tsv
 * REF-SOURCES: src/core/ngx_string.c
 *
 * Columns: total | offset | n | buffer hex before | buffer hex after
 *          ngx_explicit_memzero(buffer + offset, n).
 */

#include <ngx_config.h>
#include <ngx_core.h>

#include "common.h"


int
main(int argc, char **argv)
{
    ref_t    r;
    u_char  *p;
    size_t   total, offset, n, len;
    char    *hex;

    ref_open(&r, argc, argv);

    while (ref_next(&r)) {
        ref_fields(&r, 5);
        total = (size_t) ref_u64(&r, r.f[0], 10);
        offset = (size_t) ref_u64(&r, r.f[1], 10);
        n = (size_t) ref_u64(&r, r.f[2], 10);
        p = ref_unhex(&r, r.f[3], &len);

        if (len != total || offset > total || n > total - offset) {
            ref_die(&r, "invalid layout");
        }

        ngx_explicit_memzero(p + offset, n);

        hex = malloc(2 * len + 2);
        ref_tohex(p, len, hex);
        ref_eq(&r, "ngx_explicit_memzero", r.f[4], hex);

        free(hex);
        free(p);
    }

    return ref_close(&r);
}
