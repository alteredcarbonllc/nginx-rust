/*
 * REF-FIXTURE: hash_key.tsv
 * REF-SOURCES: src/core/ngx_hash.c
 *
 * ngx_hash_key, ngx_hash_key_lc and ngx_hash_strlow. Generator
 * (--generate) and verifier.
 *
 * Columns: input hex ("-" = empty) | ngx_hash_key | ngx_hash_key_lc |
 *          ngx_hash_strlow return value | ngx_hash_strlow output hex.
 * Keys are ngx_uint_t (64-bit, wrapping) in decimal.
 */

#include <ngx_config.h>
#include <ngx_core.h>

#include "common.h"
#include "rng.h"


#define ROWS     8192
#define MAX_IN   96


static void
row(ref_t *r, const char *hex, char *out)
{
    u_char      *p, *low;
    size_t       n;
    ngx_uint_t   strlow;
    char        *lhex;

    p = ref_unhex_dash(r, hex, &n);
    low = calloc(1, n + 1);
    lhex = malloc(2 * n + 2);

    strlow = ngx_hash_strlow(low, p, n);
    ref_tohex_dash(low, n, lhex);

    sprintf(out, "%llu\t%llu\t%llu\t%s",
            (unsigned long long) ngx_hash_key(p, n),
            (unsigned long long) ngx_hash_key_lc(p, n),
            (unsigned long long) strlow, lhex);

    free(lhex);
    free(low);
    free(p);
}


static void
generate(void)
{
    static const char  alphabet[] = "AZaz09-_.:/\x80\xff\x00";

    ref_t   r;
    size_t  i, n, k;
    char    hex[2 * MAX_IN + 2], out[2 * MAX_IN + 128];

    memset(&r, 0, sizeof(r));
    r.path = "generator";

    for (i = 0; i < ROWS; i++) {
        n = (i < 16) ? i : ref_rand_below(MAX_IN + 1);

        for (k = 0; k < n; k++) {
            sprintf(hex + 2 * k, "%02x", ref_rand_below(3)
                    ? (unsigned) (u_char) alphabet[ref_rand_below(
                                                    sizeof(alphabet) - 1)]
                    : (unsigned) ref_rand_below(256));
        }

        if (n == 0) {
            strcpy(hex, "-");
        }

        row(&r, hex, out);
        printf("%s\t%s\n", hex, out);
    }
}


int
main(int argc, char **argv)
{
    ref_t  r;
    char   out[2 * MAX_IN + 128], *f[4];

    if (argc == 2 && strcmp(argv[1], "--generate") == 0) {
        generate();
        return 0;
    }

    ref_open(&r, argc, argv);

    while (ref_next(&r)) {
        ref_fields(&r, 5);
        row(&r, r.f[0], out);

        if (ref_split(out, '\t', f, 4) != 4) {
            ref_die(&r, "internal");
        }

        ref_eq(&r, "ngx_hash_key", r.f[1], f[0]);
        ref_eq(&r, "ngx_hash_key_lc", r.f[2], f[1]);
        ref_eq(&r, "ngx_hash_strlow key", r.f[3], f[2]);
        ref_eq(&r, "ngx_hash_strlow bytes", r.f[4], f[3]);
    }

    return ref_close(&r);
}
