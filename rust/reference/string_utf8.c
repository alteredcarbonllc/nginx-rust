/*
 * REF-FIXTURE: string_utf8.tsv
 * REF-SOURCES: src/core/ngx_string.c
 *
 * Columns: input hex | cap | ngx_utf8_decode code | decode cursor advance |
 *          ngx_utf8_length | ngx_utf8_cpystrn end offset | copied bytes hex.
 * ngx_utf8_decode() is not called for empty input (it would read *p with
 * n == 0); "NONE" and cursor 0 are expected then.
 * ngx_utf8_cpystrn(dst, src, cap, len): copied bytes are dst[0..end]
 * including the terminating NUL; "-" and offset 0 when cap == 0.
 */

#include <ngx_config.h>
#include <ngx_core.h>

#include "common.h"


int
main(int argc, char **argv)
{
    ref_t     r;
    u_char   *p, *cur, *dst, *end;
    size_t    n, cap, copied;
    uint32_t  code;
    char     *hex;

    ref_open(&r, argc, argv);

    while (ref_next(&r)) {
        ref_fields(&r, 7);
        p = ref_unhex_dash(&r, r.f[0], &n);
        cap = (size_t) ref_u64(&r, r.f[1], 10);

        if (n == 0) {
            ref_eq(&r, "ngx_utf8_decode", r.f[2], "NONE");
            ref_eq(&r, "ngx_utf8_decode cursor", r.f[3], "0");

        } else {
            cur = p;
            code = ngx_utf8_decode(&cur, n);
            ref_eq_u64(&r, "ngx_utf8_decode", ref_u64(&r, r.f[2], 10), code);
            ref_eq_i64(&r, "ngx_utf8_decode cursor", r.f[3],
                       (long long) (cur - p));
        }

        ref_eq_i64(&r, "ngx_utf8_length", r.f[4],
                   (long long) ngx_utf8_length(p, n));

        dst = calloc(1, cap + REF_GUARD);
        end = ngx_utf8_cpystrn(dst, p, cap, n);
        copied = cap ? (size_t) (end - dst) + 1 : 0;
        ref_eq_i64(&r, "ngx_utf8_cpystrn offset", r.f[5],
                   (long long) (end - dst));

        hex = malloc(2 * copied + 2);
        ref_tohex_dash(dst, copied, hex);
        ref_eq(&r, "ngx_utf8_cpystrn bytes", r.f[6], hex);

        free(hex);
        free(dst);
        free(p);
    }

    return ref_close(&r);
}
