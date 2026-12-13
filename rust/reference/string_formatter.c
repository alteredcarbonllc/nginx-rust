/*
 * REF-FIXTURE: string_formatter.tsv
 * REF-SOURCES: src/core/ngx_string.c
 *
 * Columns: scenario | cap | a (u64) | b (i64) | float index | data hex | n |
 *          then (bytes hex, end offset) for ngx_sprintf, ngx_snprintf(cap),
 *          ngx_slprintf(buf + cap) and ngx_vslprintf(buf + cap).
 * Each scenario is a fixed format string with C arguments of the exact
 * types ngx_vslprintf() reads for it; the table mirrors scenario() in
 * rust/crates/nginx-core/src/ngx_string_formatter.rs.
 * The destination is 1024 bytes of 0xa5; every byte past the end offset
 * must stay 0xa5. ngx_sprintf() runs with its own unbounded "last".
 */

#include <ngx_config.h>
#include <ngx_core.h>

#include "common.h"


#define DST_SIZE  1024


static const double  floats[] = {
    0.0, 1.0, 1.5, 2.125, 1.234375, 99.5, 15.0, -0.0, -1.25, -2.0, -0.125,
    42.375, 0.999, 99.999
};


static u_char *
vcall(u_char *buf, u_char *last, const char *fmt, ...)
{
    u_char   *p;
    va_list   args;

    va_start(args, fmt);
    p = ngx_vslprintf(buf, last, fmt, args);
    va_end(args);

    return p;
}


#define CALL(fmt, ...)                                                       \
    switch (entry) {                                                         \
    case 0: p = ngx_sprintf(buf, fmt, ##__VA_ARGS__); break;                 \
    case 1: p = ngx_snprintf(buf, cap, fmt, ##__VA_ARGS__); break;           \
    case 2: p = ngx_slprintf(buf, buf + cap, fmt, ##__VA_ARGS__); break;     \
    default: p = vcall(buf, buf + cap, fmt, ##__VA_ARGS__); break;           \
    }


static u_char *
run(ref_t *r, int entry, u_char *buf, size_t cap, ngx_uint_t kind,
    uint64_t a, int64_t b, double f, u_char *data, size_t len, size_t n)
{
    u_char                *p;
    u_char                 ca;
    ngx_str_t              v;
    ngx_variable_value_t   vv;

    ca = (u_char) (a & 255);
    v.len = len;
    v.data = data;
    ngx_memzero(&vv, sizeof(vv));
    vv.len = (unsigned) len;
    vv.data = data;

    switch (kind) {
    case 0:  CALL("%d", (int) b); break;
    case 1:  CALL("%ud", (u_int) a); break;
    case 2:  CALL("%05d", (int) b); break;
    case 3:  CALL("%8i", (ngx_int_t) b); break;
    case 4:  CALL("%mi", (ngx_int_t) b); break;
    case 5:  CALL("%mA", (ngx_atomic_int_t) b); break;
    case 6:  CALL("%xD", (uint32_t) a); break;
    case 7:  CALL("%XL", (int64_t) a); break;
    case 8:  CALL("%uXL", (uint64_t) a); break;
    case 9:  CALL("%O", (off_t) b); break;
    case 10: CALL("%P", (ngx_pid_t) (int) b); break;
    case 11: CALL("%T", (time_t) b); break;
    case 12: CALL("%M", (ngx_msec_t) a); break;
    case 13: CALL("%uz", (size_t) a); break;
    case 14: CALL("%z", (ssize_t) b); break;
    case 15: CALL("%r", (rlim_t) b); break;
    case 16: CALL("%p", (void *) (uintptr_t) a); break;
    case 17: CALL("%f", f); break;
    case 18: CALL("%0.3f", f); break;
    case 19: CALL("%12.5f", f); break;
    case 20: CALL("%s", data); break;
    case 21: CALL("%Xs", data); break;
    case 22: CALL("%*s", n, data); break;
    case 23: CALL("%*Xs", n, data); break;
    case 24: CALL("%V", &v); break;
    case 25: CALL("%Xv", &vv); break;
    case 26: CALL("%c", (int) ca); break;
    case 27: CALL("%Z"); break;
    case 28: CALL("%N"); break;
    case 29: CALL("%%%%"); break;
    case 30: CALL("pre=%d;hex=%XL", (int) b, (int64_t) a); break;
    case 31: CALL("a:%V b:%uD", &v, (uint32_t) a); break;
    case 32: CALL("h:%*xs t:%c", n, data, (int) ca); break;
    case 33: CALL("%umA", (ngx_atomic_uint_t) a); break;
    case 34: CALL("%03uL", (uint64_t) a); break;
    case 35: CALL("%0mA", (ngx_atomic_int_t) b); break;
    case 36: CALL("%7.2f", f); break;
    case 37: CALL("%d-%d", (int) b, (int) a); break;
    case 38: CALL("%v", &vv); break;
    case 39: CALL("abc"); break;
    default:
        ref_die(r, "unknown scenario %lu", (unsigned long) kind);
        return NULL;
    }

    return p;
}


int
main(int argc, char **argv)
{
    static const char  *names[] = {
        "ngx_sprintf", "ngx_snprintf", "ngx_slprintf", "ngx_vslprintf"
    };

    ref_t       r;
    u_char     *data, *buf, *end;
    size_t      len, cap, n, i, pos;
    uint64_t    a;
    int64_t     b;
    ngx_uint_t  kind, fi;
    int         entry;
    char       *hex;

    ref_open(&r, argc, argv);
    buf = malloc(DST_SIZE);
    hex = malloc(2 * DST_SIZE + 2);

    while (ref_next(&r)) {
        ref_fields(&r, 15);
        kind = (ngx_uint_t) ref_u64(&r, r.f[0], 10);
        cap = (size_t) ref_u64(&r, r.f[1], 10);
        a = ref_u64(&r, r.f[2], 10);
        b = ref_i64(&r, r.f[3]);
        fi = (ngx_uint_t) ref_u64(&r, r.f[4], 10);
        data = ref_unhex_dash(&r, r.f[5], &len);
        n = (size_t) ref_u64(&r, r.f[6], 10);

        if (fi >= sizeof(floats) / sizeof(floats[0]) || cap >= DST_SIZE
            || n > len)
        {
            ref_die(&r, "argument out of range");
        }

        for (entry = 0; entry < 4; entry++) {
            memset(buf, 0xa5, DST_SIZE);
            end = run(&r, entry, buf, cap, kind, a, b, floats[fi], data, len,
                      n);
            pos = (size_t) (end - buf);

            if (pos >= DST_SIZE) {
                ref_die(&r, "%s wrote past the test buffer", names[entry]);
            }

            ref_eq_i64(&r, names[entry], r.f[8 + 2 * entry], (long long) pos);
            ref_tohex_dash(buf, pos, hex);
            ref_eq(&r, names[entry], r.f[7 + 2 * entry], hex);

            r.checked++;

            for (i = pos; i < DST_SIZE; i++) {
                if (buf[i] != 0xa5) {
                    r.failed++;
                    fprintf(stderr, "%s:%zu: %s: guard byte %zu overwritten\n",
                            r.path, r.lineno, names[entry], i);
                    break;
                }
            }
        }

        free(data);
    }

    free(buf);
    free(hex);

    return ref_close(&r);
}
