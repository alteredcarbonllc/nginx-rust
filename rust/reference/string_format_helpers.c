/*
 * REF-FIXTURE: string_format_helpers.tsv
 * REF-SOURCES: src/core/ngx_string.c
 * REF-EXTRACT: src/core/ngx_string.c ngx_sprintf_num
 * REF-EXTRACT: src/core/ngx_string.c ngx_sprintf_str
 *
 * ngx_sprintf_num() and ngx_sprintf_str() are static in ngx_string.c; they
 * are compiled here from verbatim copies of their definitions.
 *
 * Columns: number | zero (pad byte) | hexadecimal mode | width | cap |
 *          source hex | len (SIZE_MAX = NUL-terminated) |
 *          ngx_sprintf_num bytes hex | its end offset |
 *          ngx_sprintf_str bytes hex | its end offset.
 * The destination is cap bytes (last = buf + cap) followed by two 0xa5
 * guard bytes, which must stay untouched.
 */

#include <ngx_config.h>
#include <ngx_core.h>

#include "common.h"


#include "ngx_sprintf_num.c"
#include "ngx_sprintf_str.c"


static void
check(ref_t *r, const char *what, const char *exp_hex, const char *exp_end,
    u_char *dst, u_char *end, size_t cap)
{
    char  *hex;

    ref_eq_i64(r, what, exp_end, (long long) (end - dst));

    hex = malloc(2 * cap + 4);
    ref_tohex_dash(dst, (size_t) (end - dst), hex);
    ref_eq(r, what, exp_hex, hex);
    free(hex);

    r->checked++;

    if (dst[cap] != 0xa5 || dst[cap + 1] != 0xa5) {
        r->failed++;
        fprintf(stderr, "%s:%zu: %s: guard bytes overwritten\n",
                r->path, r->lineno, what);
    }
}


int
main(int argc, char **argv)
{
    ref_t       r;
    u_char     *src, *dst, *end;
    uint64_t    number;
    u_char      zero;
    ngx_uint_t  mode, width;
    size_t      cap, n, len;

    ref_open(&r, argc, argv);

    while (ref_next(&r)) {
        ref_fields(&r, 11);
        number = ref_u64(&r, r.f[0], 10);
        zero = (u_char) ref_u64(&r, r.f[1], 10);
        mode = (ngx_uint_t) ref_u64(&r, r.f[2], 10);
        width = (ngx_uint_t) ref_u64(&r, r.f[3], 10);
        cap = (size_t) ref_u64(&r, r.f[4], 10);
        src = ref_unhex_dash(&r, r.f[5], &n);
        len = (size_t) ref_u64(&r, r.f[6], 10);

        if (len != (size_t) -1 && len > n) {
            ref_die(&r, "len exceeds the source");
        }

        dst = malloc(cap + 2);

        memset(dst, 0xa5, cap + 2);
        end = ngx_sprintf_num(dst, dst + cap, number, zero, mode, width);
        check(&r, "ngx_sprintf_num", r.f[7], r.f[8], dst, end, cap);

        memset(dst, 0xa5, cap + 2);
        end = ngx_sprintf_str(dst, dst + cap, src, len, mode);
        check(&r, "ngx_sprintf_str", r.f[9], r.f[10], dst, end, cap);

        free(dst);
        free(src);
    }

    return ref_close(&r);
}
