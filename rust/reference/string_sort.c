/*
 * REF-FIXTURE: string_sort.tsv
 * REF-SOURCES: src/core/ngx_string.c src/os/unix/ngx_alloc.c
 *
 * Columns: record size | record count | comparator mode | input hex |
 *          sorted hex | comparator call count.
 * Comparator modes (on record bytes l, r):
 *   0 l[0] asc, 1 l[0] desc, 2 l[0] & 15, 3 l[0] & 3, 4 last byte,
 *   5 l[0] then l[1] (when size > 1), 6 l[0] as signed char.
 * The comparator returns -1/0/1; ngx_sort() only tests "> 0".
 */

#include <ngx_config.h>
#include <ngx_core.h>

#include "common.h"
#include "stubs.h"


static ngx_uint_t  mode;
static size_t      size;
static size_t      calls;


static ngx_int_t
order(int a, int b)
{
    return (a > b) - (a < b);
}


static ngx_int_t
cmp(const void *one, const void *two)
{
    const u_char  *l = one, *r = two;
    ngx_int_t      c;

    calls++;

    switch (mode) {
    case 0: return order(l[0], r[0]);
    case 1: return order(r[0], l[0]);
    case 2: return order(l[0] & 15, r[0] & 15);
    case 3: return order(l[0] & 3, r[0] & 3);
    case 4: return order(l[size - 1], r[size - 1]);
    case 5:
        c = order(l[0], r[0]);
        return (c == 0 && size > 1) ? order(l[1], r[1]) : c;
    default:
        return order((signed char) l[0], (signed char) r[0]);
    }
}


int
main(int argc, char **argv)
{
    ref_t    r;
    u_char  *p;
    size_t   n, len;
    char    *hex;

    ref_stubs_init();
    ref_open(&r, argc, argv);

    while (ref_next(&r)) {
        ref_fields(&r, 6);
        size = (size_t) ref_u64(&r, r.f[0], 10);
        n = (size_t) ref_u64(&r, r.f[1], 10);
        mode = (ngx_uint_t) ref_u64(&r, r.f[2], 10);
        p = ref_unhex_dash(&r, r.f[3], &len);

        if (size == 0 || mode > 6 || len != n * size) {
            ref_die(&r, "invalid record layout");
        }

        calls = 0;
        ngx_sort(p, n, size, cmp);

        hex = malloc(2 * len + 2);
        ref_tohex_dash(p, len, hex);
        ref_eq(&r, "ngx_sort bytes", r.f[4], hex);
        ref_eq_i64(&r, "ngx_sort calls", r.f[5], (long long) calls);

        free(hex);
        free(p);
    }

    return ref_close(&r);
}
