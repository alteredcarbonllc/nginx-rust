/*
 * REF-FIXTURE: string_copy_compare.tsv
 * REF-SOURCES: src/core/ngx_string.c
 * REF-EXTRACT: src/core/ngx_string.c ngx_filename_cmp
 *
 * Columns: left hex | right hex | n | ngx_cpystrn end offset |
 *          destination buffer hex (n + 4 bytes, prefilled with 0xa5) |
 *          ngx_dns_strcmp(left, right) | ngx_filename_cmp(left, right, n) |
 *          ngx_filename_cmp built with NGX_HAVE_CASELESS_FILESYSTEM.
 * "-" is the empty byte string; strings are passed NUL-terminated.
 * The caseless column uses a verbatim copy of ngx_filename_cmp() compiled
 * with NGX_HAVE_CASELESS_FILESYSTEM = 1 (Linux builds it case-sensitive).
 */

#include <ngx_config.h>
#include <ngx_core.h>

#include "common.h"


#undef  NGX_HAVE_CASELESS_FILESYSTEM
#define NGX_HAVE_CASELESS_FILESYSTEM  1
#define ngx_filename_cmp  ref_filename_cmp_caseless
static
#include "ngx_filename_cmp.c"
#undef  ngx_filename_cmp


int
main(int argc, char **argv)
{
    ref_t    r;
    u_char  *a, *b, *dst, *end;
    size_t   na, nb, n;
    char    *hex;

    ref_open(&r, argc, argv);

    while (ref_next(&r)) {
        ref_fields(&r, 8);
        a = ref_unhex_dash(&r, r.f[0], &na);
        b = ref_unhex_dash(&r, r.f[1], &nb);
        n = (size_t) ref_u64(&r, r.f[2], 10);

        dst = malloc(n + 4);
        memset(dst, 0xa5, n + 4);
        end = ngx_cpystrn(dst, a, n);
        ref_eq_i64(&r, "ngx_cpystrn offset", r.f[3], (long long) (end - dst));

        hex = malloc(2 * (n + 4) + 2);
        ref_tohex_dash(dst, n + 4, hex);
        ref_eq(&r, "ngx_cpystrn buffer", r.f[4], hex);

        ref_eq_i64(&r, "ngx_dns_strcmp", r.f[5],
                   (long long) ngx_dns_strcmp(a, b));
        ref_eq_i64(&r, "ngx_filename_cmp", r.f[6],
                   (long long) ngx_filename_cmp(a, b, n));
        ref_eq_i64(&r, "ngx_filename_cmp(caseless)", r.f[7],
                   (long long) ref_filename_cmp_caseless(a, b, n));

        free(hex);
        free(dst);
        free(a);
        free(b);
    }

    return ref_close(&r);
}
