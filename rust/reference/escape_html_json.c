/*
 * REF-FIXTURE: escape_html_json.tsv
 * REF-SOURCES: src/core/ngx_string.c
 *
 * Columns: input hex | ngx_escape_html(NULL, ...) extra length |
 *          HTML-escaped bytes hex | ngx_escape_json(NULL, ...) extra length |
 *          JSON-escaped bytes hex. "-" is the empty byte string.
 */

#include <ngx_config.h>
#include <ngx_core.h>

#include "common.h"


static void
check(ref_t *r, const char *what, const char *exp_extra, const char *exp_hex,
    u_char *p, size_t n, uintptr_t (*fn)(u_char *, u_char *, size_t))
{
    uintptr_t   extra;
    u_char     *out, *end;
    char       *hex;

    extra = fn(NULL, p, n);
    ref_eq_u64(r, what, ref_u64(r, exp_extra, 10), extra);

    out = malloc(n + extra + 1);
    end = (u_char *) fn(out, p, n);
    hex = malloc(2 * (size_t) (end - out) + 2);
    ref_tohex_dash(out, (size_t) (end - out), hex);
    ref_eq(r, what, exp_hex, hex);

    free(hex);
    free(out);
}


int
main(int argc, char **argv)
{
    ref_t    r;
    u_char  *p;
    size_t   n;

    ref_open(&r, argc, argv);

    while (ref_next(&r)) {
        ref_fields(&r, 5);
        p = ref_unhex_dash(&r, r.f[0], &n);

        check(&r, "ngx_escape_html", r.f[1], r.f[2], p, n, ngx_escape_html);
        check(&r, "ngx_escape_json", r.f[3], r.f[4], p, n, ngx_escape_json);

        free(p);
    }

    return ref_close(&r);
}
