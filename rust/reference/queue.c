/*
 * REF-FIXTURE: queue.tsv
 * REF-SOURCES: src/core/ngx_queue.c
 *
 * ngx_queue.h macros and ngx_queue_middle/ngx_queue_sort on an arena of
 * ngx_queue_t nodes. Generator (--generate) and verifier.
 *
 * Nodes 0..2 are queue heads (sentinels), nodes 3.. are elements. Before
 * the trace every node is self-linked (prev = next = itself), which is
 * ngx_queue_init() for the heads; element links are then only set by the
 * macros. Default build: NGX_DEBUG off, so ngx_queue_remove() leaves the
 * removed node's own links unchanged.
 *
 * Trace:
 *   I:<h>          ngx_queue_init                -> "-"
 *   H:<h>:<x>      ngx_queue_insert_head         -> "-"
 *   T:<h>:<x>      ngx_queue_insert_tail         -> "-"
 *   R:<x>          ngx_queue_remove              -> "-"
 *   S:<h>:<q>:<n>  ngx_queue_split               -> "-"
 *   D:<h>:<n>      ngx_queue_add                 -> "-"
 *   E:<h>          ngx_queue_empty               -> "0" | "1"
 *   M:<h>          ngx_queue_middle              -> node index
 *   O:<h>          ngx_queue_sort by element key -> comparator calls
 * The comparator returns key(a) - key(b); keys are column 2.
 *
 * Columns: element count | keys (comma separated, "-" if none) | trace |
 *          outputs | final links ("<prev>:<next>" for every node, ";").
 *
 * Half of the generated rows first insert every element (mostly into head
 * 0). Generated traces keep every queue well formed: elements are inserted only
 * when they belong to no queue, removed only when they do, split only at
 * an element of the queue into a head holding nothing, and a head that was
 * added into another queue (whose links are then stale) is re-initialised
 * before reuse. On a malformed queue ngx_queue_middle() may not terminate.
 */

#include <ngx_config.h>
#include <ngx_core.h>

#include "common.h"
#include "rng.h"


#define ROWS       4096
#define HEADS      3
#define MAX_NODES  (HEADS + 16)
#define MAX_OPS    64
#define MAX_LEN    (MAX_OPS * 16)


static ngx_queue_t  node[MAX_NODES];
static size_t       nnodes;
static long         key[MAX_NODES];
static size_t       calls;


static size_t
idx(ngx_queue_t *q)
{
    if (q < node || q >= node + nnodes) {
        return (size_t) -1;
    }

    return (size_t) (q - node);
}


static ngx_int_t
cmp(const ngx_queue_t *a, const ngx_queue_t *b)
{
    calls++;
    return key[a - node] - key[b - node];
}


static void
reset(size_t n)
{
    size_t  i;

    nnodes = HEADS + n;

    for (i = 0; i < nnodes; i++) {
        node[i].prev = &node[i];
        node[i].next = &node[i];
    }
}


static void
step(ref_t *r, char *op, char *tok)
{
    char         *parts[5];
    size_t        nparts, a[4], i;
    ngx_queue_t  *h, *x;

    nparts = ref_split(op, ':', parts, 5);
    memset(a, 0, sizeof(a));

    if (nparts < 2) {
        ref_die(r, "bad operation '%s'", parts[0]);
    }

    for (i = 1; i < nparts; i++) {
        a[i - 1] = (size_t) ref_u64(r, parts[i], 10);

        if (a[i - 1] >= nnodes) {
            ref_die(r, "node out of range");
        }
    }

    h = &node[a[0]];
    x = (nparts > 2) ? &node[a[1]] : NULL;
    strcpy(tok, "-");

    switch (parts[0][0]) {
    case 'I': ngx_queue_init(h); return;
    case 'H': ngx_queue_insert_head(h, x); return;
    case 'T': ngx_queue_insert_tail(h, x); return;
    case 'R': ngx_queue_remove(h); return;
    case 'S': ngx_queue_split(h, x, &node[a[2]]); return;
    case 'D': ngx_queue_add(h, x); return;
    case 'E': strcpy(tok, ngx_queue_empty(h) ? "1" : "0"); return;
    case 'M': sprintf(tok, "%zu", idx(ngx_queue_middle(h))); return;
    case 'O':
        calls = 0;
        ngx_queue_sort(h, cmp);
        sprintf(tok, "%zu", calls);
        return;
    }

    ref_die(r, "bad operation '%s'", parts[0]);
}


static void
links(char *out)
{
    size_t  i;

    for (i = 0; i < nnodes; i++) {
        out += sprintf(out, "%s%zu:%zu", i ? ";" : "", idx(node[i].prev),
                       idx(node[i].next));
    }
}


/* Generator model: owner[x] = head or -1; usable[h] = head is a queue. */

static int  owner[MAX_NODES];
static int  usable[HEADS];


static void
rescan(void)
{
    size_t        h, guard;
    ngx_queue_t  *q;

    for (h = HEADS; h < nnodes; h++) {
        owner[h] = -1;
    }

    for (h = 0; h < HEADS; h++) {
        if (!usable[h]) {
            continue;
        }

        guard = 0;

        for (q = node[h].next; q != &node[h]; q = q->next) {
            if (++guard > MAX_NODES) {
                abort();
            }

            owner[idx(q)] = (int) h;
        }
    }
}


static size_t
count_in(size_t h, size_t *out)
{
    size_t  x, n;

    n = 0;

    for (x = HEADS; x < nnodes; x++) {
        if (owner[x] == (int) h) {
            out[n++] = x;
        }
    }

    return n;
}


static void
generate(void)
{
    static char   trace[MAX_LEN], out[MAX_LEN], fin[MAX_NODES * 24];
    static char   op[64], text[64], tok[32], keys[MAX_NODES * 4];

    ref_t   r;
    size_t  row, n, nops, i, h, g, x, members[MAX_NODES], cnt, free_x;
    size_t  pick[MAX_NODES];
    char   *t, *o, *kp;
    int     kind, done;

    memset(&r, 0, sizeof(r));
    r.path = "generator";

    for (row = 0; row < ROWS; row++) {
        n = ref_rand_below(17);
        reset(n);
        kp = keys;
        *kp = '\0';

        for (x = HEADS; x < nnodes; x++) {
            key[x] = (long) ref_rand_below(n < 6 ? 3 : 7);
            kp += sprintf(kp, "%s%ld", x == HEADS ? "" : ",", key[x]);
        }

        if (n == 0) {
            strcpy(keys, "-");
        }

        for (h = 0; h < HEADS; h++) {
            usable[h] = 1;
        }

        nops = 1 + ref_rand_below(30);
        t = trace;
        o = out;
        i = 0;

        /* half of the rows start with well-filled queues, so that sort and
         * middle run on long queues with duplicate keys */
        if (ref_rand_below(2)) {
            for (x = HEADS; x < nnodes; x++) {
                h = ref_rand_below(4) ? 0 : 1 + ref_rand_below(HEADS - 1);
                sprintf(op, "%c:%zu:%zu", ref_rand_below(2) ? 'H' : 'T', h, x);
                t += sprintf(t, "%s%s", i ? "," : "", op);
                strcpy(text, op);
                step(&r, text, tok);
                o += sprintf(o, "%s%s", i ? "," : "", tok);
                i++;
            }

            nops += i;
        }

        for ( /* void */ ; i < nops; i++) {
            rescan();
            done = 0;

            while (!done) {
                kind = (int) ref_rand_below(100);
                h = ref_rand_below(HEADS);

                if (!usable[h]) {
                    sprintf(op, "I:%zu", h);
                    usable[h] = 1;
                    done = 1;
                    break;
                }

                free_x = 0;

                for (x = HEADS; x < nnodes; x++) {
                    if (owner[x] == -1) {
                        pick[free_x++] = x;
                    }
                }

                cnt = count_in(h, members);

                if (kind < 30 && free_x) {
                    sprintf(op, "%c:%zu:%zu", ref_rand_below(2) ? 'H' : 'T',
                            h, pick[ref_rand_below(free_x)]);
                    done = 1;

                } else if (kind < 42 && cnt) {
                    sprintf(op, "R:%zu", members[ref_rand_below(cnt)]);
                    done = 1;

                } else if (kind < 52 && cnt) {
                    g = (h + 1 + ref_rand_below(HEADS - 1)) % HEADS;

                    if (usable[g] && count_in(g, pick) == 0) {
                        sprintf(op, "S:%zu:%zu:%zu", h,
                                members[ref_rand_below(cnt)], g);
                        done = 1;
                    }

                } else if (kind < 62) {
                    g = (h + 1 + ref_rand_below(HEADS - 1)) % HEADS;

                    if (usable[g]) {
                        sprintf(op, "D:%zu:%zu", h, g);
                        usable[g] = 0;     /* its links are now stale */
                        done = 1;
                    }

                } else if (kind < 70) {
                    sprintf(op, "E:%zu", h);
                    done = 1;

                } else if (kind < 82) {
                    sprintf(op, "M:%zu", h);
                    done = 1;

                } else if (kind < 94) {
                    sprintf(op, "O:%zu", h);
                    done = 1;

                } else {
                    sprintf(op, "I:%zu", h);

                    /* re-initialising a non-empty head orphans its elements */
                    if (cnt == 0) {
                        done = 1;
                    }
                }
            }

            t += sprintf(t, "%s%s", i ? "," : "", op);
            strcpy(text, op);
            step(&r, text, tok);
            o += sprintf(o, "%s%s", i ? "," : "", tok);
        }

        links(fin);

        printf("%zu\t%s\t%s\t%s\t%s\n", n, keys, trace, out, fin);
    }
}


int
main(int argc, char **argv)
{
    static char  *ops[MAX_OPS], *kv[MAX_NODES];
    static char   out[MAX_LEN], fin[MAX_NODES * 24], tok[32];

    ref_t   r;
    size_t  n, nops, nk, i;
    char   *o;

    if (argc == 2 && strcmp(argv[1], "--generate") == 0) {
        generate();
        return 0;
    }

    ref_open(&r, argc, argv);

    while (ref_next(&r)) {
        ref_fields(&r, 5);
        n = (size_t) ref_u64(&r, r.f[0], 10);

        if (n > MAX_NODES - HEADS) {
            ref_die(&r, "too many elements");
        }

        reset(n);

        if (strcmp(r.f[1], "-") != 0) {
            nk = ref_split(r.f[1], ',', kv, MAX_NODES);

            if (nk != n) {
                ref_die(&r, "key count");
            }

            for (i = 0; i < n; i++) {
                key[HEADS + i] = (long) ref_i64(&r, kv[i]);
            }
        }

        nops = ref_split(r.f[2], ',', ops, MAX_OPS);
        o = out;

        for (i = 0; i < nops; i++) {
            step(&r, ops[i], tok);
            o += sprintf(o, "%s%s", i ? "," : "", tok);
        }

        links(fin);
        ref_eq(&r, "outputs", r.f[3], out);
        ref_eq(&r, "links", r.f[4], fin);
    }

    return ref_close(&r);
}
