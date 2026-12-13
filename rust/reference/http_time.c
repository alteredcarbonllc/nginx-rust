/*
 * REF-FIXTURE: http_time.tsv
 * REF-SOURCES: src/core/ngx_parse_time.c
 *
 * Columns: input hex | ngx_parse_http_time (time_t, NGX_ERROR = -1).
 * Requires 64-bit time_t (Linux x86_64).
 */

#include <ngx_config.h>
#include <ngx_core.h>

#include "common.h"


int
main(int argc, char **argv)
{
    ref_t    r;
    u_char  *p;
    size_t   n;
    char     buf[32];

    if (sizeof(time_t) != 8) {
        fprintf(stderr, "http_time: 64-bit time_t required\n");
        return 2;
    }

    ref_open(&r, argc, argv);

    while (ref_next(&r)) {
        ref_fields(&r, 2);
        p = ref_unhex(&r, r.f[0], &n);
        snprintf(buf, sizeof(buf), "%lld",
                 (long long) ngx_parse_http_time(p, n));
        ref_eq(&r, "ngx_parse_http_time", r.f[1], buf);
        free(p);
    }

    return ref_close(&r);
}
