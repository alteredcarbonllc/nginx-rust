/*
 * Shared helpers for the C reference verifiers.
 *
 * Each verifier reads one fixture file from
 * rust/crates/nginx-core/tests/fixtures/, recomputes every expected output
 * with the unmodified NGINX C code and compares it with the stored value.
 * The process exits non-zero on the first malformed line or on any mismatch.
 */

#ifndef REF_COMMON_H
#define REF_COMMON_H

#include <ctype.h>
#include <errno.h>
#include <inttypes.h>
#include <stdarg.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>


#define REF_MAX_FIELDS  64
#define REF_GUARD       16


typedef struct {
    FILE        *fp;
    const char  *path;
    char        *line;
    size_t       cap;
    size_t       lineno;
    size_t       nfields;
    char        *f[REF_MAX_FIELDS];
    size_t       checked;
    size_t       failed;
} ref_t;


static void
ref_die(ref_t *r, const char *fmt, ...)
{
    va_list  ap;

    fprintf(stderr, "%s:%zu: ", r ? r->path : "?", r ? r->lineno : 0);
    va_start(ap, fmt);
    vfprintf(stderr, fmt, ap);
    va_end(ap);
    fputc('\n', stderr);
    exit(2);
}


static void
ref_open(ref_t *r, int argc, char **argv)
{
    memset(r, 0, sizeof(*r));

    if (argc != 2) {
        fprintf(stderr, "usage: %s FIXTURE.tsv\n", argv[0]);
        exit(2);
    }

    r->path = argv[1];
    r->fp = fopen(r->path, "r");

    if (r->fp == NULL) {
        fprintf(stderr, "%s: %s\n", r->path, strerror(errno));
        exit(2);
    }
}


/* Reads the next line and splits it on '\t'. Returns 0 at EOF. */

static int
ref_next(ref_t *r)
{
    ssize_t  n;
    char    *p;

    n = getline(&r->line, &r->cap, r->fp);

    if (n < 0) {
        return 0;
    }

    r->lineno++;

    if (n > 0 && r->line[n - 1] == '\n') {
        r->line[--n] = '\0';
    }

    r->nfields = 0;
    p = r->line;

    for ( ;; ) {
        if (r->nfields == REF_MAX_FIELDS) {
            ref_die(r, "too many fields");
        }

        r->f[r->nfields++] = p;
        p = strchr(p, '\t');

        if (p == NULL) {
            break;
        }

        *p++ = '\0';
    }

    return 1;
}


static void
ref_fields(ref_t *r, size_t n)
{
    if (r->nfields != n) {
        ref_die(r, "expected %zu fields, got %zu", n, r->nfields);
    }
}


static int
ref_hexval(int c)
{
    if (c >= '0' && c <= '9') {
        return c - '0';
    }

    if (c >= 'a' && c <= 'f') {
        return c - 'a' + 10;
    }

    if (c >= 'A' && c <= 'F') {
        return c - 'A' + 10;
    }

    return -1;
}


/*
 * Decodes hex into a fresh buffer followed by REF_GUARD NUL bytes, so C
 * functions that expect NUL-terminated strings stop inside the allocation.
 */

static unsigned char *
ref_unhex(ref_t *r, const char *hex, size_t *len)
{
    size_t          n, i;
    int             hi, lo;
    unsigned char  *buf;

    n = strlen(hex);

    if (n % 2) {
        ref_die(r, "odd hex length");
    }

    buf = calloc(1, n / 2 + REF_GUARD);

    if (buf == NULL) {
        ref_die(r, "out of memory");
    }

    for (i = 0; i < n / 2; i++) {
        hi = ref_hexval((unsigned char) hex[2 * i]);
        lo = ref_hexval((unsigned char) hex[2 * i + 1]);

        if (hi < 0 || lo < 0) {
            ref_die(r, "invalid hex");
        }

        buf[i] = (unsigned char) (hi << 4 | lo);
    }

    *len = n / 2;

    return buf;
}


static unsigned long long
ref_u64(ref_t *r, const char *s, int base)
{
    char               *end;
    unsigned long long  v;

    errno = 0;
    v = strtoull(s, &end, base);

    if (*s == '\0' || *end != '\0' || errno) {
        ref_die(r, "invalid unsigned number '%s'", s);
    }

    return v;
}


static long long
ref_i64(ref_t *r, const char *s)
{
    char       *end;
    long long   v;

    errno = 0;
    v = strtoll(s, &end, 10);

    if (*s == '\0' || *end != '\0' || errno) {
        ref_die(r, "invalid signed number '%s'", s);
    }

    return v;
}


/* Records one comparison of a stored field with a recomputed string. */

static void
ref_eq(ref_t *r, const char *what, const char *expected, const char *actual)
{
    r->checked++;

    if (strcmp(expected, actual) != 0) {
        r->failed++;

        if (r->failed <= 20) {
            fprintf(stderr, "%s:%zu: %s: fixture '%s', C '%s'\n",
                    r->path, r->lineno, what, expected, actual);
        }
    }
}


static void
ref_eq_u64(ref_t *r, const char *what, unsigned long long expected,
    unsigned long long actual)
{
    char  e[32], a[32];

    snprintf(e, sizeof(e), "%llu", expected);
    snprintf(a, sizeof(a), "%llu", actual);
    ref_eq(r, what, e, a);
}


static void
ref_tohex(const unsigned char *p, size_t len, char *out)
{
    static const char  hex[] = "0123456789abcdef";
    size_t             i;

    for (i = 0; i < len; i++) {
        out[2 * i] = hex[p[i] >> 4];
        out[2 * i + 1] = hex[p[i] & 0xf];
    }

    out[2 * len] = '\0';
}


static int
ref_close(ref_t *r)
{
    fclose(r->fp);
    free(r->line);

    if (r->lineno == 0) {
        fprintf(stderr, "%s: empty fixture\n", r->path);
        return 2;
    }

    printf("%-34s %6zu lines %8zu checks %s\n", strrchr(r->path, '/') ? strrchr(r->path, '/') + 1 : r->path, r->lineno,
           r->checked, r->failed ? "FAIL" : "ok");

    if (r->failed) {
        fprintf(stderr, "%s: %zu mismatches\n", r->path, r->failed);
        return 1;
    }

    return 0;
}


/* Hex field where "-" stands for the empty byte string. */

static unsigned char *
ref_unhex_dash(ref_t *r, const char *hex, size_t *len)
{
    return ref_unhex(r, strcmp(hex, "-") == 0 ? "" : hex, len);
}


/* Hex encoding where the empty byte string is written as "-". */

static void
ref_tohex_dash(const unsigned char *p, size_t len, char *out)
{
    if (len == 0) {
        strcpy(out, "-");
        return;
    }

    ref_tohex(p, len, out);
}


static void
ref_eq_i64(ref_t *r, const char *what, const char *expected, long long actual)
{
    char  buf[32];

    snprintf(buf, sizeof(buf), "%lld", actual);
    ref_eq(r, what, expected, buf);
}


/* Compares only the sign of a memcmp()-style result. */

static void
ref_eq_sign(ref_t *r, const char *what, const char *expected, long long actual)
{
    long long  e;

    e = ref_i64(r, expected);
    ref_eq_u64(r, what, (unsigned long long) ((e > 0) - (e < 0) + 1),
               (unsigned long long) ((actual > 0) - (actual < 0) + 1));
}


/* Splits s in place at every sep; aborts beyond max parts. */

static size_t
ref_split(char *s, char sep, char **out, size_t max)
{
    size_t  n;

    n = 0;

    for ( ;; ) {
        if (n == max) {
            abort();
        }

        out[n++] = s;
        s = strchr(s, sep);

        if (s == NULL) {
            return n;
        }

        *s++ = '\0';
    }
}


#endif /* REF_COMMON_H */
