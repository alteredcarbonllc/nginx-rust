/*
 * REF-FIXTURE: crc32.tsv
 * REF-SOURCES: src/core/ngx_crc32.c
 *
 * Columns: input hex | ngx_crc32_short | ngx_crc32_long | ngx_crc32c_long |
 *          CRC32 incremental | CRC32C incremental (all %08x).
 * Incremental split: [0, n/3), [n/3, max(n-1, n/3)), [max(n-1, n/3), n),
 * identical to the Rust test.
 */

#include <ngx_config.h>
#include <ngx_core.h>

#include "common.h"


int
main(int argc, char **argv)
{
    ref_t      r;
    u_char    *p;
    size_t     n, a, b, i;
    uint32_t   v[5], crc, crcc;
    char       buf[16];
    size_t     cut[4];

    ref_open(&r, argc, argv);

    while (ref_next(&r)) {
        ref_fields(&r, 6);
        p = ref_unhex(&r, r.f[0], &n);

        v[0] = ngx_crc32_short(p, n);
        v[1] = ngx_crc32_long(p, n);
        v[2] = ngx_crc32c_long(p, n);

        a = n / 3;
        b = (n ? n - 1 : 0);
        b = (b > a) ? b : a;
        cut[0] = 0; cut[1] = a; cut[2] = b; cut[3] = n;

        ngx_crc32_init(crc);
        ngx_crc32c_init(crcc);

        for (i = 0; i < 3; i++) {
            ngx_crc32_update(&crc, p + cut[i], cut[i + 1] - cut[i]);
            ngx_crc32c_update(&crcc, p + cut[i], cut[i + 1] - cut[i]);
        }

        ngx_crc32_final(crc);
        ngx_crc32c_final(crcc);
        v[3] = crc;
        v[4] = crcc;

        for (i = 0; i < 5; i++) {
            snprintf(buf, sizeof(buf), "%08x", v[i]);
            ref_eq(&r, "crc", r.f[i + 1], buf);
        }

        free(p);
    }

    return ref_close(&r);
}
