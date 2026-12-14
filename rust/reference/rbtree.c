/*
 * REF-FIXTURE: rbtree.tsv
 * REF-SOURCES: src/core/ngx_rbtree.c
 *
 * ngx_rbtree_insert (with ngx_rbtree_insert_value or
 * ngx_rbtree_insert_timer_value), ngx_rbtree_delete, ngx_rbtree_next and
 * ngx_rbtree_min on an arena of ngx_rbtree_node_t. Generator (--generate)
 * and verifier.
 *
 * Node 0 is the sentinel (ngx_rbtree_init: black); nodes 1.. are elements,
 * zero-filled before the trace. Every field of every node, the sentinel
 * included, is compared at the end: C writes the sentinel's parent during
 * delete, and delete clears the removed node's links and key.
 *
 * Trace:
 *   I:<x>:<key>  set node x's key (hex), ngx_rbtree_insert -> root index
 *   D:<x>        ngx_rbtree_delete                       -> root index
 *   N:<x>        ngx_rbtree_next                         -> index | "-"
 *   M            ngx_rbtree_min(root) if not empty       -> index | "-"
 *
 * Columns: insert function ("value" | "timer") | node count (sentinel
 *          included) | trace | outputs | root | nodes, one
 *          "<parent>,<left>,<right>,<color>,<key hex>" per node (";"
 *          separated; NULL is "N").
 *
 * Generated traces insert only nodes that are not in the tree and delete
 * or step from only nodes that are. Keys repeat often; timer rows use keys
 * around 2^64 - 1 so that the wrapping comparison is exercised.
 */

#include <ngx_config.h>
#include <ngx_core.h>

#include "common.h"
#include "rng.h"


#define ROWS       4096
#define MAX_NODES  48
#define MAX_OPS    160
#define MAX_LEN    (MAX_OPS * 32)


static ngx_rbtree_node_t  node[MAX_NODES];
static size_t             nnodes;
static ngx_rbtree_t       tree;


static void
idx(ngx_rbtree_node_t *n, char *out)
{
    if (n == NULL) {
        strcpy(out, "N");

    } else if (n < node || n >= node + nnodes) {
        strcpy(out, "?");

    } else {
        sprintf(out, "%zu", (size_t) (n - node));
    }
}


static void
reset(int timer, size_t n)
{
    nnodes = n;
    memset(node, 0, sizeof(node));
    ngx_rbtree_init(&tree, &node[0],
                    timer ? ngx_rbtree_insert_timer_value
                          : ngx_rbtree_insert_value);
}


static void
step(ref_t *r, char *op, char *tok)
{
    char               *parts[4];
    size_t              nparts, x;
    ngx_rbtree_node_t  *n;

    nparts = ref_split(op, ':', parts, 4);

    if (parts[0][0] == 'M' && nparts == 1) {
        if (tree.root == tree.sentinel) {
            strcpy(tok, "-");

        } else {
            idx(ngx_rbtree_min(tree.root, tree.sentinel), tok);
        }

        return;
    }

    if (nparts < 2) {
        ref_die(r, "bad operation '%s'", parts[0]);
    }

    x = (size_t) ref_u64(r, parts[1], 10);

    if (x == 0 || x >= nnodes) {
        ref_die(r, "node out of range");
    }

    switch (parts[0][0]) {

    case 'I':
        if (nparts != 3) {
            ref_die(r, "insert without key");
        }

        node[x].key = (ngx_rbtree_key_t) ref_u64(r, parts[2], 16);
        ngx_rbtree_insert(&tree, &node[x]);
        idx(tree.root, tok);
        return;

    case 'D':
        ngx_rbtree_delete(&tree, &node[x]);
        idx(tree.root, tok);
        return;

    case 'N':
        n = ngx_rbtree_next(&tree, &node[x]);
        idx(n, tok);

        if (n == NULL) {
            strcpy(tok, "-");
        }

        return;
    }

    ref_die(r, "bad operation '%s'", parts[0]);
}


static void
dump(char *root, char *out)
{
    size_t  i;
    char    p[8], l[8], rr[8];

    idx(tree.root, root);

    for (i = 0; i < nnodes; i++) {
        idx(node[i].parent, p);
        idx(node[i].left, l);
        idx(node[i].right, rr);
        out += sprintf(out, "%s%s,%s,%s,%u,%llx", i ? ";" : "", p, l, rr,
                       (unsigned) node[i].color,
                       (unsigned long long) node[i].key);
    }
}


static ngx_rbtree_key_t
pick_key(int timer, ngx_rbtree_key_t base, size_t spread)
{
    if (timer) {
        /* around the wrap point: base is near 2^64 - 1 */
        return base + (ngx_rbtree_key_t) ref_rand_below(spread);
    }

    if (ref_rand_below(8) == 0) {
        return ref_rand();                      /* full 64-bit range */
    }

    return (ngx_rbtree_key_t) ref_rand_below(spread);
}


static void
generate(void)
{
    static char  trace[MAX_LEN], out[MAX_LEN], fin[MAX_NODES * 64];
    static char  op[64], text[64], tok[16], root[8];
    static int   in[MAX_NODES];

    ref_t             r;
    size_t            row, n, nops, i, x, members, spread, k;
    ngx_rbtree_key_t  base;
    int               timer;
    char             *t, *o;

    memset(&r, 0, sizeof(r));
    r.path = "generator";

    for (row = 0; row < ROWS; row++) {
        timer = (int) ref_rand_below(3) == 0;
        n = 2 + ref_rand_below(MAX_NODES - 1);
        nops = 1 + ref_rand_below(MAX_OPS);
        spread = 2 + ref_rand_below(n * 2);
        base = (ngx_rbtree_key_t) 0 - (ngx_rbtree_key_t) (spread / 2);

        reset(timer, n);
        memset(in, 0, sizeof(in));
        members = 0;
        t = trace;
        o = out;

        for (i = 0; i < nops; i++) {
            k = ref_rand_below(100);

            /* grow first, then mix: inserts win while the tree is small */
            if (members == 0 || (k < 55 && members < n - 1)) {
                do {
                    x = 1 + ref_rand_below(n - 1);
                } while (in[x]);

                sprintf(op, "I:%zu:%llx", x,
                        (unsigned long long) pick_key(timer, base, spread));
                in[x] = 1;
                members++;

            } else {
                do {
                    x = 1 + ref_rand_below(n - 1);
                } while (!in[x]);

                if (k < 85) {
                    sprintf(op, "D:%zu", x);
                    in[x] = 0;
                    members--;

                } else if (k < 95) {
                    sprintf(op, "N:%zu", x);

                } else {
                    strcpy(op, "M");
                }
            }

            t += sprintf(t, "%s%s", i ? "," : "", op);
            strcpy(text, op);
            step(&r, text, tok);
            o += sprintf(o, "%s%s", i ? "," : "", tok);
        }

        dump(root, fin);
        printf("%s\t%zu\t%s\t%s\t%s\t%s\n", timer ? "timer" : "value", n,
               trace, out, root, fin);
    }
}


int
main(int argc, char **argv)
{
    static char  *ops[MAX_OPS];
    static char   out[MAX_LEN], fin[MAX_NODES * 64], tok[16], root[8];

    ref_t   r;
    size_t  n, nops, i;
    char   *o;

    if (argc == 2 && strcmp(argv[1], "--generate") == 0) {
        generate();
        return 0;
    }

    ref_open(&r, argc, argv);

    while (ref_next(&r)) {
        ref_fields(&r, 6);
        n = (size_t) ref_u64(&r, r.f[1], 10);

        if (n < 2 || n > MAX_NODES) {
            ref_die(&r, "node count");
        }

        if (strcmp(r.f[0], "timer") != 0 && strcmp(r.f[0], "value") != 0) {
            ref_die(&r, "insert function");
        }

        reset(strcmp(r.f[0], "timer") == 0, n);
        nops = ref_split(r.f[2], ',', ops, MAX_OPS);
        o = out;

        for (i = 0; i < nops; i++) {
            step(&r, ops[i], tok);
            o += sprintf(o, "%s%s", i ? "," : "", tok);
        }

        dump(root, fin);
        ref_eq(&r, "outputs", r.f[3], out);
        ref_eq(&r, "root", r.f[4], root);
        ref_eq(&r, "nodes", r.f[5], fin);
    }

    return ref_close(&r);
}
