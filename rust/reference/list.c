/*
 * REF-FIXTURE: list.tsv
 * REF-SOURCES: src/core/ngx_list.c src/core/ngx_palloc.c src/os/unix/ngx_alloc.c
 * REF-LDFLAGS: -Wl,--wrap=free -Wl,--wrap=posix_memalign -Wl,--wrap=malloc
 *
 * ngx_list_create, ngx_list_init (inline in ngx_list.h) and ngx_list_push on
 * a real pool, interleaved with ngx_palloc and with numbered native
 * allocation failures (palloc_faults.h). Generator (--generate) and
 * verifier.
 *
 * Trace (list ids are assigned to every C/I operation, in order):
 *   C:<n>:<size>  ngx_list_create  -> "<header>|<elts>" | "NULL"
 *   I:<n>:<size>  ngx_list_init on a caller-owned header
 *                                  -> "-|<elts>" | "NULL"
 *   P:<id>        ngx_list_push    -> "<elts>#<index>" in the last part, or
 *                                     "+<part>|<elts>#0" when a new part
 *                                     was linked | "NULL"
 *   A:<n>         ngx_palloc       -> "<slot>" | "NULL"
 * Allocations render as in palloc_common.h. Elements returned by a push are
 * filled with (id * 37 + seq * 11 + k * 3 + 1) & 0xff, seq = element number
 * in the whole list, k = byte; at the end every list must still hold it.
 *
 * Columns: pool size | fault set | trace | ngx_create_pool "OK"/"NULL" |
 *          outputs | lists ("<elts>/<nelts>+..." per part then
 *          ":<ok|bad>", "X" failed; ";" separated) | pool->max |
 *          block count | current block | block states | large states |
 *          native allocation calls.
 * When ngx_create_pool fails, columns 5..11 are "-" and the call count 1.
 *
 * Generated traces never push onto a list with nalloc 0: C would link a
 * part of 0 bytes and return elements outside it (NRS-042).
 */

#include <ngx_config.h>
#include <ngx_core.h>

#include "common.h"
#include "stubs.h"
#include "palloc_common.h"
#include "palloc_trace.h"
#include "palloc_faults.h"


#define ROWS     4096
#define MAX_LST  64
#define MAX_LEN  (MAX_OPS * 48)


static const size_t  pool_sizes[] = {
    112, 128, 160, 200, 256, 384, 512, 1024, 2048, 4096
};

static const size_t  elt_sizes[] = { 1, 2, 4, 8, 12, 16, 24, 40, 64, 100 };


typedef struct {
    ngx_list_t   own;       /* storage for ngx_list_init() */
    ngx_list_t  *l;         /* NULL: failed */
    size_t       count;     /* elements pushed */
} slot_t;


typedef struct {
    char             create[8];
    char             out[MAX_LEN];
    char             lists[MAX_LST * 256];
    ref_pool_desc_t  d;
    char             calls[24];
} result_t;


static slot_t  lst[MAX_LST];
static size_t  nlst;


static u_char
pattern(size_t id, size_t seq, size_t k)
{
    return (u_char) ((id * 37 + seq * 11 + k * 3 + 1) & 0xff);
}


static int
intact(size_t id, ngx_list_t *l)
{
    ngx_list_part_t  *part;
    size_t            i, k, seq;
    u_char           *p;

    seq = 0;

    for (part = &l->part; part; part = part->next) {
        for (i = 0; i < part->nelts; i++, seq++) {
            p = (u_char *) part->elts + i * l->size;

            for (k = 0; k < l->size; k++) {
                if (p[k] != pattern(id, seq, k)) {
                    return 0;
                }
            }
        }
    }

    return 1;
}


static void
step(ref_t *r, ngx_pool_t *pool, char *op, char *tok)
{
    char             *parts[4], slot[64], hdr[64];
    size_t            nparts, id, n, size, k;
    ngx_list_t       *l;
    ngx_list_part_t  *before;
    u_char           *p;

    nparts = ref_split(op, ':', parts, 4);

    switch (parts[0][0]) {

    case 'C':
    case 'I':
        if (nparts != 3 || nlst == MAX_LST) {
            ref_die(r, "bad create");
        }

        n = (size_t) ref_u64(r, parts[1], 10);
        size = (size_t) ref_u64(r, parts[2], 10);
        id = nlst++;
        lst[id].count = 0;

        ref_count_allocs = 1;

        if (parts[0][0] == 'C') {
            l = ngx_list_create(pool, n, size);

        } else {
            l = &lst[id].own;
            if (ngx_list_init(l, pool, n, size) != NGX_OK) {
                l = NULL;
            }
        }

        ref_count_allocs = 0;
        lst[id].l = l;

        if (l == NULL) {
            strcpy(tok, "NULL");
            return;
        }

        if (parts[0][0] == 'C') {
            ref_render(pool, l, hdr);

        } else {
            strcpy(hdr, "-");
        }

        ref_render(pool, l->part.elts, slot);
        sprintf(tok, "%s|%s", hdr, slot);
        return;

    case 'P':
        id = (size_t) ref_u64(r, parts[1], 10);

        if (id >= nlst || lst[id].l == NULL) {
            ref_die(r, "push onto a missing list");
        }

        l = lst[id].l;

        if (l->nalloc == 0) {
            ref_die(r, "ngx_list_push on nalloc 0 is outside the C contract");
        }

        before = l->last;

        ref_count_allocs = 1;
        p = ngx_list_push(l);
        ref_count_allocs = 0;

        if (p == NULL) {
            strcpy(tok, "NULL");
            return;
        }

        for (k = 0; k < l->size; k++) {
            p[k] = pattern(id, lst[id].count, k);
        }

        lst[id].count++;
        ref_render(pool, l->last->elts, slot);

        if (l->last != before) {
            ref_render(pool, l->last, hdr);
            sprintf(tok, "+%s|%s#%lu", hdr, slot,
                    (unsigned long) (l->last->nelts - 1));

        } else {
            sprintf(tok, "%s#%lu", slot, (unsigned long) (l->last->nelts - 1));
        }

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
    ngx_list_part_t  *part;
    size_t            i;
    char             *o, slot[64];

    sprintf(res->calls, "%llu", (unsigned long long) ref_os_calls);

    if (pool == NULL) {
        strcpy(res->create, "NULL");
        strcpy(res->out, "-");
        strcpy(res->lists, "-");
        strcpy(res->d.max, "-");
        strcpy(res->d.blocks, "-");
        strcpy(res->d.current, "-");
        strcpy(res->d.states, "-");
        strcpy(res->d.large, "-");
        return;
    }

    strcpy(res->create, "OK");
    o = res->lists;

    for (i = 0; i < nlst; i++) {
        if (i) {
            *o++ = ';';
        }

        if (lst[i].l == NULL) {
            o += sprintf(o, "X");
            continue;
        }

        for (part = &lst[i].l->part; part; part = part->next) {
            ref_render(pool, part->elts, slot);
            o += sprintf(o, "%s%s/%lu", part == &lst[i].l->part ? "" : "+",
                         slot, (unsigned long) part->nelts);
        }

        o += sprintf(o, ":%s", intact(i, lst[i].l) ? "ok" : "bad");
    }

    if (nlst == 0) {
        strcpy(res->lists, "-");
    }

    ref_describe_pool(pool, &res->d);
    ngx_destroy_pool(pool);
}


static void
generate(void)
{
    static char   trace[MAX_LEN], op[64], text[64], tok[128];
    static size_t live[MAX_LST];

    ref_t         r;
    ngx_pool_t   *pool;
    result_t      res;
    size_t        row, nops, i, size, nlive, kind;
    char         *t, *o, faults[256];

    memset(&r, 0, sizeof(r));
    r.path = "generator";

    for (row = 0; row < ROWS; row++) {
        size = pool_sizes[ref_rand_below(sizeof(pool_sizes)
                                         / sizeof(pool_sizes[0]))];
        nops = 1 + ref_rand_below(28);
        ref_faults_pick(2, nops + 2, 1);
        ref_faults_format(faults);

        pool = ref_create_pool_faulty(size);
        nlst = 0;
        nlive = 0;
        t = trace;
        o = res.out;

        for (i = 0; i < nops; i++) {
            kind = ref_rand_below(100);

            if (kind >= 22 && kind < 85 && nlive == 0) {
                kind = 0;
            }

            if (kind < 13) {
                sprintf(op, "C:%zu:%zu", ref_rand_below(6),
                        elt_sizes[ref_rand_below(10)]);

            } else if (kind < 22) {
                sprintf(op, "I:%zu:%zu", ref_rand_below(6),
                        elt_sizes[ref_rand_below(10)]);

            } else if (kind < 85) {
                sprintf(op, "P:%zu", live[ref_rand_below(nlive)]);

            } else {
                sprintf(op, "A:%zu", ref_rand_below(10) < 2
                                     ? 4096 + ref_rand_below(4000)
                                     : ref_rand_below(200));
            }

            t += sprintf(t, "%s%s", i ? "," : "", op);

            if (pool == NULL) {
                continue;
            }

            strcpy(text, op);
            step(&r, pool, text, tok);
            o += sprintf(o, "%s%s", i ? "," : "", tok);

            /* only lists that exist and have capacity can be pushed */
            if ((op[0] == 'C' || op[0] == 'I') && lst[nlst - 1].l
                && lst[nlst - 1].l->nalloc)
            {
                live[nlive++] = nlst - 1;
            }
        }

        finish(pool, &res);

        printf("%zu\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\n", size,
               faults, trace, res.create, res.out, res.lists, res.d.max,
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
        nlst = 0;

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
        ref_eq(&r, "lists", r.f[5], res.lists);
        ref_eq(&r, "pool max", r.f[6], res.d.max);
        ref_eq(&r, "block count", r.f[7], res.d.blocks);
        ref_eq(&r, "current block", r.f[8], res.d.current);
        ref_eq(&r, "block states", r.f[9], res.d.states);
        ref_eq(&r, "large states", r.f[10], res.d.large);
        ref_eq(&r, "native allocation calls", r.f[11], res.calls);
    }

    return ref_close(&r);
}
