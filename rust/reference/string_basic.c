/*
 * REF-FIXTURE: string_basic.tsv
 * REF-SOURCES: src/core/ngx_string.c
 *
 * Columns: a hex | b hex | n | ngx_strlow(a) hex | ngx_strnlen(a, len(a)) |
 *          ngx_strcasecmp(a, b) | ngx_strncasecmp(a, b, n) |
 *          ngx_rstrncmp(a, b, n) | ngx_rstrncasecmp(a, b, n) |
 *          ngx_memn2cmp(a, b, len(a), len(b)).
 * "-" is the empty byte string. a and b are passed NUL-terminated.
 * ngx_memn2cmp() is compared by sign only (memcmp() contract).
 */

#include <ngx_config.h>
#include <ngx_core.h>

#include "common.h"


int
main(int argc, char **argv)
{
    ref_t    r;
    u_char  *a, *b, *low;
    size_t   na, nb, n;
    char    *hex;

    ref_open(&r, argc, argv);

    while (ref_next(&r)) {
        ref_fields(&r, 10);
        a = ref_unhex_dash(&r, r.f[0], &na);
        b = ref_unhex_dash(&r, r.f[1], &nb);
        n = (size_t) ref_u64(&r, r.f[2], 10);

        if (n > na || n > nb) {
            ref_die(&r, "n exceeds an operand; reverse compares undefined");
        }

        low = malloc(na + 1);
        hex = malloc(2 * na + 2);
        ngx_strlow(low, a, na);
        ref_tohex_dash(low, na, hex);
        ref_eq(&r, "ngx_strlow", r.f[3], hex);

        ref_eq_i64(&r, "ngx_strnlen", r.f[4], (long long) ngx_strnlen(a, na));
        ref_eq_i64(&r, "ngx_strcasecmp", r.f[5],
                   (long long) ngx_strcasecmp(a, b));
        ref_eq_i64(&r, "ngx_strncasecmp", r.f[6],
                   (long long) ngx_strncasecmp(a, b, n));
        ref_eq_i64(&r, "ngx_rstrncmp", r.f[7],
                   (long long) ngx_rstrncmp(a, b, n));
        ref_eq_i64(&r, "ngx_rstrncasecmp", r.f[8],
                   (long long) ngx_rstrncasecmp(a, b, n));
        ref_eq_sign(&r, "ngx_memn2cmp", r.f[9],
                    (long long) ngx_memn2cmp(a, b, na, nb));

        free(a);
        free(b);
        free(low);
        free(hex);
    }

    return ref_close(&r);
}
