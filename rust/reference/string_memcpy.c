/*
 * REF-FIXTURE: string_memcpy.tsv
 * REF-SOURCES: src/core/ngx_string.c
 * REF-EXTRACT: src/core/ngx_string.c ngx_memcpy
 *
 * ngx_memcpy() has two compile-time forms in ngx_string.h:
 *   NGX_MEMCPY_LIMIT == 0: macro "(void) memcpy(dst, src, n)", no value;
 *   NGX_MEMCPY_LIMIT  > 0: function in ngx_string.c that logs an alert
 *                         "memcpy %uz bytes" and calls ngx_debug_point()
 *                         when n > NGX_MEMCPY_LIMIT, then returns memcpy().
 * Limit 0 uses the header macro of this build. Limits 1, 8, 32 and 64 use
 * verbatim copies of the function compiled with that NGX_MEMCPY_LIMIT, with
 * ngx_log_error() and ngx_debug_point() redirected to an event recorder.
 *
 * Columns: limit | n | dst offset | src hex | 160-byte dst hex before |
 *          dst hex after | events ('L' alert, 'D' debug point; "-" none) |
 *          logged size | returned pointer (1 = dst, -1 = macro, no value).
 */

#include <ngx_config.h>
#include <ngx_core.h>

#include "common.h"


#define DST_LEN  160


static char    events[8];
static size_t  nevents;
static size_t  logged;


static void
macro_copy(void *dst, const void *src, size_t n)
{
    ngx_memcpy(dst, src, n);
}


static void
record_alert(size_t n)
{
    events[nevents++] = 'L';
    logged = n;
}


static void
record_debug_point(void)
{
    events[nevents++] = 'D';
}


#undef  ngx_memcpy
#undef  ngx_log_error
#undef  ngx_debug_point
#define ngx_log_error(level, log, err, fmt, n)  record_alert(n)
#define ngx_debug_point()                       record_debug_point()

#define NGX_MEMCPY_LIMIT  1
#define ngx_memcpy  ref_memcpy_1
static
#include "ngx_memcpy.c"
#undef  ngx_memcpy
#undef  NGX_MEMCPY_LIMIT

#define NGX_MEMCPY_LIMIT  8
#define ngx_memcpy  ref_memcpy_8
static
#include "ngx_memcpy.c"
#undef  ngx_memcpy
#undef  NGX_MEMCPY_LIMIT

#define NGX_MEMCPY_LIMIT  32
#define ngx_memcpy  ref_memcpy_32
static
#include "ngx_memcpy.c"
#undef  ngx_memcpy
#undef  NGX_MEMCPY_LIMIT

#define NGX_MEMCPY_LIMIT  64
#define ngx_memcpy  ref_memcpy_64
static
#include "ngx_memcpy.c"
#undef  ngx_memcpy
#undef  NGX_MEMCPY_LIMIT


int
main(int argc, char **argv)
{
    ref_t     r;
    u_char   *src, *dst;
    size_t    limit, n, offset, nsrc, ndst;
    void     *ret;
    int       ptr;
    char     *hex;

    ref_open(&r, argc, argv);
    hex = malloc(2 * DST_LEN + 2);

    while (ref_next(&r)) {
        ref_fields(&r, 9);
        limit = (size_t) ref_u64(&r, r.f[0], 10);
        n = (size_t) ref_u64(&r, r.f[1], 10);
        offset = (size_t) ref_u64(&r, r.f[2], 10);
        src = ref_unhex_dash(&r, r.f[3], &nsrc);
        dst = ref_unhex(&r, r.f[4], &ndst);

        if (nsrc != n || ndst != DST_LEN || offset > DST_LEN
            || n > DST_LEN - offset)
        {
            ref_die(&r, "invalid layout");
        }

        nevents = 0;
        logged = 0;
        ret = dst + offset;

        switch (limit) {
        case 0:  macro_copy(dst + offset, src, n); ret = NULL; break;
        case 1:  ret = ref_memcpy_1(dst + offset, src, n); break;
        case 8:  ret = ref_memcpy_8(dst + offset, src, n); break;
        case 32: ret = ref_memcpy_32(dst + offset, src, n); break;
        case 64: ret = ref_memcpy_64(dst + offset, src, n); break;
        default: ref_die(&r, "unsupported limit");
        }

        ptr = (limit == 0) ? -1 : (ret == dst + offset);

        ref_tohex(dst, DST_LEN, hex);
        ref_eq(&r, "ngx_memcpy bytes", r.f[5], hex);

        events[nevents] = '\0';
        ref_eq(&r, "ngx_memcpy events", r.f[6], nevents ? events : "-");
        ref_eq_i64(&r, "ngx_memcpy logged size", r.f[7], (long long) logged);
        ref_eq_i64(&r, "ngx_memcpy pointer", r.f[8], ptr);

        free(src);
        free(dst);
    }

    free(hex);

    return ref_close(&r);
}
