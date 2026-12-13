/*
 * REF-FIXTURE: string_pstrdup.tsv
 * REF-SOURCES: src/core/ngx_string.c
 * REF-EXTRACT: src/core/ngx_string.c ngx_pstrdup
 *
 * ngx_pstrdup() is compiled from a verbatim copy of its definition with
 * ngx_pnalloc() redirected to a fixture allocator: a 132-byte arena of 0xa5
 * that fails on request (fail flag) or for requests above 128 bytes. It
 * mirrors FixturePool in rust/crates/nginx-core/src/ngx_string_pstrdup.rs.
 *
 * Columns: input hex | fail flag | success | requested size |
 *          allocator calls | duplicated bytes hex ("-" if none) |
 *          arena bytes outside the duplicate still 0xa5.
 */

#include <ngx_config.h>
#include <ngx_core.h>

#include "common.h"


#define MAX_SOURCE  128
#define POOL_LEN    (MAX_SOURCE + 4)


static u_char      arena[POOL_LEN];
static int         arena_fail;
static size_t      arena_request;
static ngx_uint_t  arena_calls;


static void *
fixture_pnalloc(ngx_pool_t *pool, size_t size)
{
    arena_calls++;
    arena_request = size;

    if (arena_fail || size > MAX_SOURCE) {
        return NULL;
    }

    return arena;
}


#define ngx_pnalloc  fixture_pnalloc
#define ngx_pstrdup  ref_pstrdup
static
#include "ngx_pstrdup.c"
#undef  ngx_pstrdup
#undef  ngx_pnalloc


int
main(int argc, char **argv)
{
    ref_t      r;
    ngx_str_t  src;
    u_char    *dst;
    size_t     n, from, i;
    int        guard;
    char      *hex;

    ref_open(&r, argc, argv);

    while (ref_next(&r)) {
        ref_fields(&r, 7);
        src.data = ref_unhex_dash(&r, r.f[0], &n);
        src.len = n;

        memset(arena, 0xa5, sizeof(arena));
        arena_fail = (strcmp(r.f[1], "1") == 0);
        arena_request = 0;
        arena_calls = 0;

        dst = ref_pstrdup(NULL, &src);

        ref_eq(&r, "ngx_pstrdup status", r.f[2], dst ? "1" : "0");
        ref_eq_i64(&r, "ngx_pnalloc request", r.f[3],
                   (long long) arena_request);
        ref_eq_i64(&r, "ngx_pnalloc calls", r.f[4], (long long) arena_calls);

        hex = malloc(2 * n + 2);
        ref_tohex_dash(dst, dst ? n : 0, hex);
        ref_eq(&r, "ngx_pstrdup bytes", r.f[5], hex);

        from = dst ? n : 0;
        guard = 1;

        for (i = from; i < POOL_LEN; i++) {
            if (arena[i] != 0xa5) {
                guard = 0;
            }
        }

        ref_eq(&r, "arena guard", r.f[6], guard ? "1" : "0");

        free(hex);
        free(src.data);
    }

    return ref_close(&r);
}
