/*
 * REF-FIXTURE: string_base64.tsv
 * REF-SOURCES: src/core/ngx_string.c
 *
 * Columns: input hex | ngx_hex_dump | ngx_encode_base64 |
 *          ngx_encode_base64url | ngx_decode_base64 | ngx_decode_base64url.
 * Every output is the hex of the produced bytes ("-" when empty);
 * a decoder returning NGX_ERROR is stored as "ERR".
 */

#include <ngx_config.h>
#include <ngx_core.h>

#include "common.h"


static void
emit(ref_t *r, const char *what, const char *expected, u_char *p, size_t len)
{
    char  *hex;

    hex = malloc(2 * len + 2);
    ref_tohex_dash(p, len, hex);
    ref_eq(r, what, expected, hex);
    free(hex);
}


static void
decode(ref_t *r, const char *what, const char *expected, ngx_str_t *src,
    ngx_int_t (*fn)(ngx_str_t *, ngx_str_t *))
{
    ngx_str_t  dst;

    dst.data = malloc(ngx_base64_decoded_length(src->len) + 1);

    if (fn(&dst, src) != NGX_OK) {
        ref_eq(r, what, expected, "ERR");

    } else {
        emit(r, what, expected, dst.data, dst.len);
    }

    free(dst.data);
}


int
main(int argc, char **argv)
{
    ref_t      r;
    ngx_str_t  src, dst;
    u_char    *out, *end;
    size_t     n;

    ref_open(&r, argc, argv);

    while (ref_next(&r)) {
        ref_fields(&r, 6);
        src.data = ref_unhex_dash(&r, r.f[0], &n);
        src.len = n;

        out = malloc(2 * n + 1);
        end = ngx_hex_dump(out, src.data, n);
        emit(&r, "ngx_hex_dump", r.f[1], out, (size_t) (end - out));
        free(out);

        dst.data = malloc(ngx_base64_encoded_length(n) + 1);
        ngx_encode_base64(&dst, &src);
        emit(&r, "ngx_encode_base64", r.f[2], dst.data, dst.len);
        ngx_encode_base64url(&dst, &src);
        emit(&r, "ngx_encode_base64url", r.f[3], dst.data, dst.len);
        free(dst.data);

        decode(&r, "ngx_decode_base64", r.f[4], &src, ngx_decode_base64);
        decode(&r, "ngx_decode_base64url", r.f[5], &src,
               ngx_decode_base64url);

        free(src.data);
    }

    return ref_close(&r);
}
