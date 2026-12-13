/*
 * REF-FIXTURE: string_numeric.tsv
 * REF-SOURCES: src/core/ngx_string.c
 *
 * Columns: point | input hex | ngx_atoi | ngx_atofp(point) | ngx_atosz |
 *          ngx_atoof | ngx_atotm | ngx_hextoi. NGX_ERROR is stored as -1.
 * Linux x86_64 limits (64-bit ssize_t, off_t, time_t).
 */

#include <ngx_config.h>
#include <ngx_core.h>

#include "common.h"


int
main(int argc, char **argv)
{
    ref_t       r;
    u_char     *p;
    size_t      n;
    ngx_uint_t  point;

    ref_open(&r, argc, argv);

    while (ref_next(&r)) {
        ref_fields(&r, 8);
        point = (ngx_uint_t) ref_u64(&r, r.f[0], 10);
        p = ref_unhex(&r, r.f[1], &n);

        ref_eq_i64(&r, "ngx_atoi", r.f[2], (long long) ngx_atoi(p, n));
        ref_eq_i64(&r, "ngx_atofp", r.f[3],
                   (long long) ngx_atofp(p, n, point));
        ref_eq_i64(&r, "ngx_atosz", r.f[4], (long long) ngx_atosz(p, n));
        ref_eq_i64(&r, "ngx_atoof", r.f[5], (long long) ngx_atoof(p, n));
        ref_eq_i64(&r, "ngx_atotm", r.f[6], (long long) ngx_atotm(p, n));
        ref_eq_i64(&r, "ngx_hextoi", r.f[7], (long long) ngx_hextoi(p, n));

        free(p);
    }

    return ref_close(&r);
}
