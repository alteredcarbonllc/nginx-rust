/*
 * REF-FIXTURE: unescape_uri.tsv
 * REF-SOURCES: src/core/ngx_string.c
 *
 * Columns: type (0..7, NGX_UNESCAPE_URI = 1 | NGX_UNESCAPE_REDIRECT = 2) |
 *          input hex | src advance | dst advance | output bytes hex.
 * "-" is the empty byte string.
 */

#include <ngx_config.h>
#include <ngx_core.h>

#include "common.h"


int
main(int argc, char **argv)
{
    ref_t       r;
    u_char     *p, *src, *out, *dst;
    size_t      n;
    ngx_uint_t  type;
    char       *hex;

    ref_open(&r, argc, argv);

    while (ref_next(&r)) {
        ref_fields(&r, 5);
        type = (ngx_uint_t) ref_u64(&r, r.f[0], 10);

        if (type > 7) {
            ref_die(&r, "unescape type out of range");
        }

        p = ref_unhex_dash(&r, r.f[1], &n);
        out = calloc(1, n + REF_GUARD);

        src = p;
        dst = out;
        ngx_unescape_uri(&dst, &src, n, type);

        ref_eq_i64(&r, "ngx_unescape_uri src", r.f[2], (long long) (src - p));
        ref_eq_i64(&r, "ngx_unescape_uri dst", r.f[3],
                   (long long) (dst - out));

        hex = malloc(2 * (size_t) (dst - out) + 2);
        ref_tohex_dash(out, (size_t) (dst - out), hex);
        ref_eq(&r, "ngx_unescape_uri bytes", r.f[4], hex);

        free(hex);
        free(out);
        free(p);
    }

    return ref_close(&r);
}
