/*
 * REF-FIXTURE: escape_uri.tsv
 * REF-SOURCES: src/core/ngx_string.c
 *
 * Columns: type (NGX_ESCAPE_* 0..7) | input hex |
 *          ngx_escape_uri(NULL, ...) escape count | escaped bytes hex.
 * "-" is the empty byte string.
 */

#include <ngx_config.h>
#include <ngx_core.h>

#include "common.h"


int
main(int argc, char **argv)
{
    ref_t       r;
    u_char     *p, *out, *end;
    size_t      n;
    uintptr_t   count;
    ngx_uint_t  type;
    char       *hex;

    ref_open(&r, argc, argv);

    while (ref_next(&r)) {
        ref_fields(&r, 4);
        type = (ngx_uint_t) ref_u64(&r, r.f[0], 10);

        if (type > NGX_ESCAPE_MAIL_XTEXT) {
            ref_die(&r, "escape type out of range");
        }

        p = ref_unhex_dash(&r, r.f[1], &n);

        count = ngx_escape_uri(NULL, p, n, type);
        ref_eq_u64(&r, "ngx_escape_uri count", ref_u64(&r, r.f[2], 10),
                   count);

        out = malloc(n + 2 * count + 1);
        end = (u_char *) ngx_escape_uri(out, p, n, type);
        hex = malloc(2 * (size_t) (end - out) + 2);
        ref_tohex_dash(out, (size_t) (end - out), hex);
        ref_eq(&r, "ngx_escape_uri bytes", r.f[3], hex);

        free(hex);
        free(out);
        free(p);
    }

    return ref_close(&r);
}
