/*
 * REF-FIXTURE: string_search.tsv
 * REF-SOURCES: src/core/ngx_string.c
 *
 * Columns: haystack hex | needle hex | limit | bound |
 *          ngx_strnstr(haystack, needle, limit) |
 *          ngx_strstrn(haystack, needle, strlen(needle) - 1) |
 *          ngx_strcasestrn(haystack, needle, strlen(needle) - 1) |
 *          ngx_strlcasestrn(haystack, haystack + bound, needle,
 *                           strlen(needle) - 1).
 * Results are match offsets from haystack, or -1 for NULL. "-" is empty.
 * Both strings are NUL-terminated; the needle is used up to its first NUL.
 *
 * ngx_strlcasestrn() is not called when the needle is empty, bound exceeds
 * the haystack or strlen(needle) - 1 > bound: the C pointer arithmetic is
 * undefined there. The Rust API rejects these inputs, so -1 is expected.
 */

#include <ngx_config.h>
#include <ngx_core.h>

#include "common.h"


static long long
offset(u_char *base, u_char *p)
{
    return p ? (long long) (p - base) : -1;
}


int
main(int argc, char **argv)
{
    ref_t    r;
    u_char  *h, *nd;
    size_t   nh, nn, len, limit, bound, n;

    ref_open(&r, argc, argv);

    while (ref_next(&r)) {
        ref_fields(&r, 8);
        h = ref_unhex_dash(&r, r.f[0], &nh);
        nd = ref_unhex_dash(&r, r.f[1], &nn);
        limit = (size_t) ref_u64(&r, r.f[2], 10);
        bound = (size_t) ref_u64(&r, r.f[3], 10);

        len = ngx_strlen(nd);
        n = len ? len - 1 : 0;   /* not dereferenced for an empty needle */

        ref_eq_i64(&r, "ngx_strnstr", r.f[4],
                   offset(h, ngx_strnstr(h, (char *) nd, limit)));
        ref_eq_i64(&r, "ngx_strstrn", r.f[5],
                   offset(h, ngx_strstrn(h, (char *) nd, n)));
        ref_eq_i64(&r, "ngx_strcasestrn", r.f[6],
                   offset(h, ngx_strcasestrn(h, (char *) nd, n)));

        if (len == 0 || bound > nh || n > bound) {
            ref_eq_i64(&r, "ngx_strlcasestrn(guard)", r.f[7], -1);

        } else {
            ref_eq_i64(&r, "ngx_strlcasestrn", r.f[7],
                       offset(h, ngx_strlcasestrn(h, h + bound, nd, n)));
        }

        free(h);
        free(nd);
    }

    return ref_close(&r);
}
