/*
 * REF-FIXTURE: string_rbtree_balanced.tsv
 * REF-SOURCES: src/core/ngx_string.c src/core/ngx_rbtree.c
 *
 * String trees as NGINX uses them: ngx_rbtree_insert() with
 * ngx_str_rbtree_insert_value() as tree->insert (so the tree rebalances),
 * ngx_rbtree_delete() and ngx_str_rbtree_lookup(). Generator (--generate)
 * and verifier.
 *
 * Arena of ngx_str_node_t: node 0's ngx_rbtree_node_t is the sentinel,
 * nodes 1.. are elements, zero-filled before the trace.
 *
 * Trace:
 *   I:<x>:<key>:<hex>  node x gets key and string, ngx_rbtree_insert
 *                                                  -> root index
 *   D:<x>              ngx_rbtree_delete           -> root index
 *   L:<hash>:<hex>     ngx_str_rbtree_lookup       -> index | "-"
 * Keys and hashes are decimal and below 2^32; strings are hex ("-" = "").
 *
 * Columns: node count (sentinel included) | trace | outputs | root |
 *          nodes ("<parent>,<left>,<right>,<color>,<key>" per node, ";",
 *          NULL = "N").
 *
 * Generated traces insert only unlinked nodes and delete only linked ones.
 * Keys come from a small range and strings from a 3-letter alphabet with
 * lengths 0..3, so the key, length and memcmp tie-breaks all occur, and
 * duplicate (key, string) pairs occur too.
 */

#include <ngx_config.h>
#include <ngx_core.h>

#include "common.h"
#include "rng.h"


#define ROWS       4096
#define MAX_NODES  40
#define MAX_OPS    120
#define MAX_LEN    (MAX_OPS * 40)


static ngx_str_node_t  node[MAX_NODES];
static u_char          text[MAX_NODES][8];
static size_t          nnodes;
static ngx_rbtree_t    tree;


static void
idx(ngx_rbtree_node_t *n, char *out)
{
    size_t  i;

    if (n == NULL) {
        strcpy(out, "N");
        return;
    }

    for (i = 0; i < nnodes; i++) {
        if (&node[i].node == n) {
            sprintf(out, "%zu", i);
            return;
        }
    }

    strcpy(out, "?");
}


static void
reset(size_t n)
{
    nnodes = n;
    memset(node, 0, sizeof(node));
    ngx_rbtree_init(&tree, &node[0].node, ngx_str_rbtree_insert_value);
}


static void
step(ref_t *r, char *op, char *tok)
{
    char            *parts[5];
    size_t           nparts, x, len;
    u_char          *s;
    ngx_str_t        val;
    ngx_str_node_t  *found;
    uint32_t         hash;

    nparts = ref_split(op, ':', parts, 5);

    switch (parts[0][0]) {

    case 'I':
        if (nparts != 4) {
            ref_die(r, "bad insert");
        }

        x = (size_t) ref_u64(r, parts[1], 10);

        if (x == 0 || x >= nnodes) {
            ref_die(r, "node out of range");
        }

        s = ref_unhex_dash(r, parts[3], &len);

        if (len >= sizeof(text[0])) {
            ref_die(r, "string too long");
        }

        memcpy(text[x], s, len);
        free(s);

        node[x].node.key = (ngx_rbtree_key_t) ref_u64(r, parts[2], 10);
        node[x].str.data = text[x];
        node[x].str.len = len;
        ngx_rbtree_insert(&tree, &node[x].node);
        idx(tree.root, tok);
        return;

    case 'D':
        if (nparts != 2) {
            ref_die(r, "bad delete");
        }

        x = (size_t) ref_u64(r, parts[1], 10);

        if (x == 0 || x >= nnodes) {
            ref_die(r, "node out of range");
        }

        ngx_rbtree_delete(&tree, &node[x].node);
        idx(tree.root, tok);
        return;

    case 'L':
        if (nparts != 3) {
            ref_die(r, "bad lookup");
        }

        hash = (uint32_t) ref_u64(r, parts[1], 10);
        val.data = ref_unhex_dash(r, parts[2], &val.len);
        found = ngx_str_rbtree_lookup(&tree, &val, hash);
        free(val.data);

        if (found == NULL) {
            strcpy(tok, "-");

        } else {
            idx(&found->node, tok);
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
        idx(node[i].node.parent, p);
        idx(node[i].node.left, l);
        idx(node[i].node.right, rr);
        out += sprintf(out, "%s%s,%s,%s,%u,%llu", i ? ";" : "", p, l, rr,
                       (unsigned) node[i].node.color,
                       (unsigned long long) node[i].node.key);
    }
}


static void
random_string(char *hex)
{
    static const char  *letters[] = { "61", "62", "7a" };
    size_t               len, i;

    len = ref_rand_below(4);

    if (len == 0) {
        strcpy(hex, "-");
        return;
    }

    for (i = 0; i < len; i++) {
        strcpy(hex + 2 * i, letters[ref_rand_below(3)]);
    }
}


static void
generate(void)
{
    static char  trace[MAX_LEN], out[MAX_LEN], fin[MAX_NODES * 64];
    static char  op[64], buf[64], tok[16], root[8], hex[16];
    static int   in[MAX_NODES];

    ref_t   r;
    size_t  row, n, nops, i, x, members, keys, k;
    char   *t, *o;

    memset(&r, 0, sizeof(r));
    r.path = "generator";

    for (row = 0; row < ROWS; row++) {
        n = 2 + ref_rand_below(MAX_NODES - 1);
        nops = 1 + ref_rand_below(MAX_OPS);
        keys = 1 + ref_rand_below(6);

        reset(n);
        memset(in, 0, sizeof(in));
        members = 0;
        t = trace;
        o = out;

        for (i = 0; i < nops; i++) {
            k = ref_rand_below(100);
            random_string(hex);

            if (k < 25) {
                sprintf(op, "L:%zu:%s", ref_rand_below(keys + 1), hex);

            } else if (members == 0 || (k < 70 && members < n - 1)) {
                do {
                    x = 1 + ref_rand_below(n - 1);
                } while (in[x]);

                sprintf(op, "I:%zu:%zu:%s", x, ref_rand_below(keys), hex);
                in[x] = 1;
                members++;

            } else {
                do {
                    x = 1 + ref_rand_below(n - 1);
                } while (!in[x]);

                sprintf(op, "D:%zu", x);
                in[x] = 0;
                members--;
            }

            t += sprintf(t, "%s%s", i ? "," : "", op);
            strcpy(buf, op);
            step(&r, buf, tok);
            o += sprintf(o, "%s%s", i ? "," : "", tok);
        }

        dump(root, fin);
        printf("%zu\t%s\t%s\t%s\t%s\n", n, trace, out, root, fin);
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
        ref_fields(&r, 5);
        n = (size_t) ref_u64(&r, r.f[0], 10);

        if (n < 2 || n > MAX_NODES) {
            ref_die(&r, "node count");
        }

        reset(n);
        nops = ref_split(r.f[1], ',', ops, MAX_OPS);
        o = out;

        for (i = 0; i < nops; i++) {
            step(&r, ops[i], tok);
            o += sprintf(o, "%s%s", i ? "," : "", tok);
        }

        dump(root, fin);
        ref_eq(&r, "outputs", r.f[2], out);
        ref_eq(&r, "root", r.f[3], root);
        ref_eq(&r, "nodes", r.f[4], fin);
    }

    return ref_close(&r);
}
