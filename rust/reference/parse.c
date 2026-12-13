/*
 * REF-FIXTURE: parse.tsv
 * REF-SOURCES: src/core/ngx_parse.c src/core/ngx_string.c
 *
 * Columns: input hex | ngx_parse_size | ngx_parse_offset |
 *          ngx_parse_time(is_sec = 1) | ngx_parse_time(is_sec = 0).
 * NGX_ERROR is stored as -1. Reference limits are those of Linux x86_64.
 */

#include <ngx_config.h>
#include <ngx_core.h>

#include "common.h"


static void
check(ref_t *r, const char *what, const char *expected, long long actual)
{
    char  buf[32];

    snprintf(buf, sizeof(buf), "%lld", actual);
    ref_eq(r, what, expected, buf);
}


int
main(int argc, char **argv)
{
    ref_t      r;
    ngx_str_t  s;
    size_t     n;

    ref_open(&r, argc, argv);

    while (ref_next(&r)) {
        ref_fields(&r, 5);
        s.data = ref_unhex(&r, r.f[0], &n);
        s.len = n;

        check(&r, "ngx_parse_size", r.f[1], (long long) ngx_parse_size(&s));
        check(&r, "ngx_parse_offset", r.f[2],
              (long long) ngx_parse_offset(&s));
        check(&r, "ngx_parse_time(sec)", r.f[3],
              (long long) ngx_parse_time(&s, 1));
        check(&r, "ngx_parse_time(msec)", r.f[4],
              (long long) ngx_parse_time(&s, 0));

        free(s.data);
    }

    return ref_close(&r);
}
