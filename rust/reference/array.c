/*
 * REF-FIXTURE: array.tsv
 * REF-SOURCES: src/core/ngx_array.c src/core/ngx_palloc.c src/os/unix/ngx_alloc.c
 * REF-LDFLAGS: -Wl,--wrap=free -Wl,--wrap=posix_memalign -Wl,--wrap=malloc
 *
 * ngx_array_create, ngx_array_init (inline in ngx_array.h), ngx_array_push,
 * ngx_array_push_n and ngx_array_destroy on a real pool, interleaved with
 * ngx_palloc and with numbered native allocation failures
 * (palloc_faults.h). Generator (--generate) and verifier.
 *
 * Trace (array ids are assigned to every C/I operation, in order):
 *   C:<n>:<size>  ngx_array_create      -> "<header>|<elts>" | "NULL"
 *   I:<n>:<size>  ngx_array_init on a caller-owned header
 *                                       -> "-|<elts>" | "NULL"
 *   P:<id>        ngx_array_push        -> "<elts>#<index>" | "NULL"
 *   Q:<id>:<n>    ngx_array_push_n      -> "<elts>#<first index>" | "NULL"
 *   D:<id>        ngx_array_destroy     -> "DESTROYED"
 *   A:<n>         ngx_palloc            -> "<slot>" | "NULL"
 * Allocations render as in palloc_common.h ("S<b>:<off>", "L<slot>").
 * Every element returned by a push is filled with the byte pattern
 * (id * 37 + index * 11 + k * 3 + 1) & 0xff, k = byte within the element;
 * at the end every live array's elements must still hold that pattern,
 * which checks the copies made when an array moves.
 *
 * Columns: pool size | fault set | trace | ngx_create_pool "OK"/"NULL" |
 *          outputs | arrays ("<elts>:<nelts>:<nalloc>:<ok|bad>" per id,
 *          "X" failed, "D" destroyed; ";" separated) | pool->max |
 *          block count | current block | block states | large states |
 *          native allocation calls.
 * When ngx_create_pool fails, columns 5..11 are "-" and the call count 1.
 *
 * Inputs never overflow n * size (see NRS-040); generated traces only use
 * arrays that were created successfully and not destroyed, and never call
 * ngx_array_push() on an array whose nalloc is 0: when it cannot grow in
 * place, C keeps nalloc at 0 and returns an element outside the allocation
 * (NRS-041). ngx_array_push_n() handles nalloc 0 correctly and is used.
 */

#include <ngx_config.h>
#include <ngx_core.h>

#include "common.h"
#include "stubs.h"
#include "palloc_common.h"
#include "palloc_trace.h"
#include "palloc_faults.h"


#define ROWS     4096
#define MAX_ARR  64
#define MAX_LEN  (MAX_OPS * 48)


static const size_t  pool_sizes[] = {
    112, 128, 160, 200, 256, 384, 512, 1024, 2048, 4096
};

static const size_t  elt_sizes[] = { 1, 2, 4, 8, 12, 16, 24, 40, 64, 100 };


typedef struct {
    ngx_array_t   own;      /* storage for ngx_array_init() */
    ngx_array_t  *a;        /* NULL: failed */
    int           destroyed;
} slot_t;


typedef struct {
    char             create[8];
    char             out[MAX_LEN];
    char             arrays[MAX_ARR * 48];
    ref_pool_desc_t  d;
    char             calls[24];
} result_t;


static slot_t  arr[MAX_ARR];
static size_t  narr;


static u_char
pattern(size_t id, size_t index, size_t k)
{
    return (u_char) ((id * 37 + index * 11 + k * 3 + 1) & 0xff);
}


static void
fill(size_t id, ngx_array_t *a, size_t first, size_t n)
{
    size_t   i, k;
    u_char  *p;

    for (i = first; i < first + n; i++) {
        p = (u_char *) a->elts + i * a->size;

        for (k = 0; k < a->size; k++) {
            p[k] = pattern(id, i, k);
        }
    }
}


static int
intact(size_t id, ngx_array_t *a)
{
    size_t   i, k;
    u_char  *p;

    for (i = 0; i < a->nelts; i++) {
        p = (u_char *) a->elts + i * a->size;

        for (k = 0; k < a->size; k++) {
            if (p[k] != pattern(id, i, k)) {
                return 0;
            }
        }
    }

    return 1;
}


/* Executes one operation (op is modified in place); writes its token. */

static void
step(ref_t *r, ngx_pool_t *pool, char *op, char *tok)
{
    char         *parts[4], slot[64], hdr[64];
    size_t        nparts, id, n, size, first;
    ngx_array_t  *a;
    void         *p;

    nparts = ref_split(op, ':', parts, 4);

    switch (parts[0][0]) {

    case 'C':
    case 'I':
        if (nparts != 3 || narr == MAX_ARR) {
            ref_die(r, "bad create");
        }

        n = (size_t) ref_u64(r, parts[1], 10);
        size = (size_t) ref_u64(r, parts[2], 10);
        id = narr++;
        arr[id].destroyed = 0;

        ref_count_allocs = 1;

        if (parts[0][0] == 'C') {
            a = ngx_array_create(pool, n, size);

        } else {
            a = &arr[id].own;
            if (ngx_array_init(a, pool, n, size) != NGX_OK) {
                a = NULL;
            }
        }

        ref_count_allocs = 0;
        arr[id].a = a;

        if (a == NULL) {
            strcpy(tok, "NULL");
            return;
        }

        if (parts[0][0] == 'C') {
            ref_render(pool, a, hdr);

        } else {
            strcpy(hdr, "-");
        }

        ref_render(pool, a->elts, slot);
        sprintf(tok, "%s|%s", hdr, slot);
        return;

    case 'P':
    case 'Q':
    case 'D':
        id = (size_t) ref_u64(r, parts[1], 10);

        if (id >= narr || arr[id].a == NULL || arr[id].destroyed) {
            ref_die(r, "operation on a missing array");
        }

        a = arr[id].a;

        if (parts[0][0] == 'P' && a->nalloc == 0) {
            ref_die(r, "ngx_array_push on nalloc 0 is outside the C contract");
        }

        if (parts[0][0] == 'D') {
            ngx_array_destroy(a);
            arr[id].destroyed = 1;
            strcpy(tok, "DESTROYED");
            return;
        }

        n = (parts[0][0] == 'Q') ? (size_t) ref_u64(r, parts[2], 10) : 1;
        first = a->nelts;

        ref_count_allocs = 1;
        p = (parts[0][0] == 'P') ? ngx_array_push(a) : ngx_array_push_n(a, n);
        ref_count_allocs = 0;

        if (p == NULL) {
            strcpy(tok, "NULL");
            return;
        }

        if (p != (u_char *) a->elts + first * a->size) {
            ref_die(r, "push returned an unexpected element");
        }

        fill(id, a, first, n);
        ref_render(pool, a->elts, slot);
        sprintf(tok, "%s#%zu", slot, first);
        return;

    case 'A':
        n = (size_t) ref_u64(r, parts[1], 10);
        ref_count_allocs = 1;
        p = ngx_palloc(pool, n);
        ref_count_allocs = 0;

        if (p == NULL) {
            strcpy(tok, "NULL");

        } else {
            memset(p, 0x39, n);
            ref_render(pool, p, tok);
        }

        return;
    }

    ref_die(r, "bad operation '%s'", parts[0]);
}


static void
finish(ngx_pool_t *pool, result_t *res)
{
    size_t  i;
    char   *o, slot[64];

    sprintf(res->calls, "%llu", (unsigned long long) ref_os_calls);

    if (pool == NULL) {
        strcpy(res->create, "NULL");
        strcpy(res->out, "-");
        strcpy(res->arrays, "-");
        strcpy(res->d.max, "-");
        strcpy(res->d.blocks, "-");
        strcpy(res->d.current, "-");
        strcpy(res->d.states, "-");
        strcpy(res->d.large, "-");
        return;
    }

    strcpy(res->create, "OK");
    o = res->arrays;

    for (i = 0; i < narr; i++) {
        if (i) {
            *o++ = ';';
        }

        if (arr[i].a == NULL) {
            o += sprintf(o, "X");

        } else if (arr[i].destroyed) {
            o += sprintf(o, "D");

        } else {
            ref_render(pool, arr[i].a->elts, slot);
            o += sprintf(o, "%s:%lu:%lu:%s", slot,
                         (unsigned long) arr[i].a->nelts,
                         (unsigned long) arr[i].a->nalloc,
                         intact(i, arr[i].a) ? "ok" : "bad");
        }
    }

    if (narr == 0) {
        strcpy(res->arrays, "-");
    }

    ref_describe_pool(pool, &res->d);
    ngx_destroy_pool(pool);
}


static void
generate(void)
{
    static char   trace[MAX_LEN], op[64], text[64], tok[128];
    static size_t live[MAX_ARR];

    ref_t         r;
    ngx_pool_t   *pool;
    result_t      res;
    size_t        row, nops, i, size, nlive, k, kind;
    char         *t, *o, faults[256];

    memset(&r, 0, sizeof(r));
    r.path = "generator";

    for (row = 0; row < ROWS; row++) {
        size = pool_sizes[ref_rand_below(sizeof(pool_sizes)
                                         / sizeof(pool_sizes[0]))];
        nops = 1 + ref_rand_below(24);
        ref_faults_pick(2, nops + 2, 1);
        ref_faults_format(faults);

        pool = ref_create_pool_faulty(size);
        narr = 0;
        nlive = 0;
        t = trace;
        o = res.out;

        for (i = 0; i < nops; i++) {
            kind = ref_rand_below(100);

            if (kind >= 25 && kind < 83 && nlive == 0) {
                kind = 0;
            }

            if (kind < 15) {
                sprintf(op, "C:%zu:%zu", ref_rand_below(7),
                        elt_sizes[ref_rand_below(10)]);

            } else if (kind < 25) {
                sprintf(op, "I:%zu:%zu", ref_rand_below(7),
                        elt_sizes[ref_rand_below(10)]);

            } else if (kind < 55) {
                k = live[ref_rand_below(nlive)];

                if (pool && arr[k].a->nalloc == 0) {
                    /* push on a zero-capacity array: see NRS-041 */
                    sprintf(op, "Q:%zu:%zu", k, 1 + ref_rand_below(6));

                } else {
                    sprintf(op, "P:%zu", k);
                }

            } else if (kind < 75) {
                sprintf(op, "Q:%zu:%zu", live[ref_rand_below(nlive)],
                        ref_rand_below(7));

            } else if (kind < 83) {
                k = ref_rand_below(nlive);
                sprintf(op, "D:%zu", live[k]);
                live[k] = live[--nlive];

            } else {
                sprintf(op, "A:%zu", ref_rand_below(10) < 2
                                     ? 4096 + ref_rand_below(4000)
                                     : ref_rand_below(200));
            }

            t += sprintf(t, "%s%s", i ? "," : "", op);

            if (pool == NULL) {
                if (op[0] == 'C' || op[0] == 'I') {
                    live[nlive++] = narr++;
                }
                continue;
            }

            strcpy(text, op);
            step(&r, pool, text, tok);
            o += sprintf(o, "%s%s", i ? "," : "", tok);

            if ((op[0] == 'C' || op[0] == 'I') && arr[narr - 1].a) {
                live[nlive++] = narr - 1;
            }
        }

        finish(pool, &res);

        printf("%zu\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\n", size,
               faults, trace, res.create, res.out, res.arrays, res.d.max,
               res.d.blocks, res.d.current, res.d.states, res.d.large,
               res.calls);
    }
}


int
main(int argc, char **argv)
{
    static char     *ops[MAX_OPS];
    static char      tok[128];
    static result_t  res;

    ref_t        r;
    ngx_pool_t  *pool;
    size_t       nops, i;
    char        *o;

    ref_stubs_init();
    ref_palloc_init();

    if (argc == 2 && strcmp(argv[1], "--generate") == 0) {
        generate();
        return 0;
    }

    ref_open(&r, argc, argv);

    while (ref_next(&r)) {
        ref_fields(&r, 12);
        ref_faults_parse(&r, r.f[1]);

        pool = ref_create_pool_faulty((size_t) ref_u64(&r, r.f[0], 10));
        narr = 0;

        if (pool) {
            nops = ref_split(r.f[2], ',', ops, MAX_OPS);
            o = res.out;

            for (i = 0; i < nops; i++) {
                step(&r, pool, ops[i], tok);
                o += sprintf(o, "%s%s", i ? "," : "", tok);
            }
        }

        finish(pool, &res);

        ref_eq(&r, "ngx_create_pool", r.f[3], res.create);
        ref_eq(&r, "operations", r.f[4], res.out);
        ref_eq(&r, "arrays", r.f[5], res.arrays);
        ref_eq(&r, "pool max", r.f[6], res.d.max);
        ref_eq(&r, "block count", r.f[7], res.d.blocks);
        ref_eq(&r, "current block", r.f[8], res.d.current);
        ref_eq(&r, "block states", r.f[9], res.d.states);
        ref_eq(&r, "large states", r.f[10], res.d.large);
        ref_eq(&r, "native allocation calls", r.f[11], res.calls);
    }

    return ref_close(&r);
}
