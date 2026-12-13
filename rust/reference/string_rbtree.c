/*
 * REF-FIXTURE: string_rbtree.tsv
 * REF-SOURCES: src/core/ngx_string.c
 *
 * Unbalanced string-tree scenarios for ngx_str_rbtree_insert_value() and
 * ngx_str_rbtree_lookup(). ngx_rbtree.c is not ported yet, so the tree is
 * built without rebalancing, matching NgxStrRbTree in
 * rust/crates/nginx-core/src/ngx_string_rbtree.rs:
 *   - the first node becomes a black root with sentinel children
 *     (the empty-tree branch of ngx_rbtree_insert());
 *   - every later node is placed by ngx_str_rbtree_insert_value(root, ...),
 *     which links it and colours it red; no rotations follow.
 *
 * Columns: entries | queries | root index | topology | lookup hits.
 * entries/queries: "key:bytes;..." (key %016x, bytes hex, "-" = none or
 * empty). Indices are 1-based in insertion order, 0 = NULL/sentinel.
 * topology: "parent,left,right,red;..." per node; lookups use u32 hashes.
 */

#include <ngx_config.h>
#include <ngx_core.h>

#include "common.h"


#define MAX_ITEMS  256


typedef struct {
    uint64_t   key;
    u_char    *data;
    size_t     len;
} item_t;


static size_t
parse_items(ref_t *r, char *s, item_t *items)
{
    char    *part, *colon, *save;
    size_t   n;

    if (strcmp(s, "-") == 0) {
        return 0;
    }

    n = 0;

    for (part = strtok_r(s, ";", &save);
         part;
         part = strtok_r(NULL, ";", &save))
    {
        if (n == MAX_ITEMS) {
            ref_die(r, "too many items");
        }

        colon = strchr(part, ':');

        if (colon == NULL) {
            ref_die(r, "item without ':'");
        }

        *colon = '\0';
        items[n].key = ref_u64(r, part, 16);
        items[n].data = ref_unhex_dash(r, colon + 1, &items[n].len);
        n++;
    }

    return n;
}


static size_t
index_of(ngx_str_node_t *nodes, size_t count, ngx_rbtree_node_t *node,
    ngx_rbtree_node_t *sentinel)
{
    size_t  i;

    if (node == NULL || node == sentinel) {
        return 0;
    }

    for (i = 0; i < count; i++) {
        if (&nodes[i].node == node) {
            return i + 1;
        }
    }

    return (size_t) -1;
}


static void
append(char **p, const char *sep, size_t v)
{
    *p += sprintf(*p, "%s%zu", sep, v);
}


int
main(int argc, char **argv)
{
    static item_t          entries[MAX_ITEMS], queries[MAX_ITEMS];
    static ngx_str_node_t  nodes[MAX_ITEMS];

    ref_t               r;
    ngx_rbtree_t        tree;
    ngx_rbtree_node_t   sentinel, *node;
    ngx_str_node_t     *found;
    ngx_str_t           val;
    size_t              ne, nq, i;
    char               *out, *p;

    ref_open(&r, argc, argv);
    out = malloc(MAX_ITEMS * 64);

    while (ref_next(&r)) {
        ref_fields(&r, 5);
        ne = parse_items(&r, r.f[0], entries);
        nq = parse_items(&r, r.f[1], queries);

        ngx_rbtree_init(&tree, &sentinel, ngx_str_rbtree_insert_value);
        ngx_memzero(nodes, sizeof(nodes));

        for (i = 0; i < ne; i++) {
            node = &nodes[i].node;
            node->key = (ngx_rbtree_key_t) entries[i].key;
            nodes[i].str.data = entries[i].data;
            nodes[i].str.len = entries[i].len;

            if (tree.root == &sentinel) {
                node->parent = NULL;
                node->left = &sentinel;
                node->right = &sentinel;
                ngx_rbt_black(node);
                tree.root = node;

            } else {
                ngx_str_rbtree_insert_value(tree.root, node, &sentinel);
            }
        }

        ref_eq_i64(&r, "root", r.f[2],
                   (long long) index_of(nodes, ne, tree.root, &sentinel));

        p = out;
        *p = '\0';

        for (i = 0; i < ne; i++) {
            node = &nodes[i].node;
            append(&p, i ? ";" : "", index_of(nodes, ne, node->parent,
                                              &sentinel));
            append(&p, ",", index_of(nodes, ne, node->left, &sentinel));
            append(&p, ",", index_of(nodes, ne, node->right, &sentinel));
            append(&p, ",", ngx_rbt_is_red(node) ? 1 : 0);
        }

        ref_eq(&r, "topology", r.f[3], ne ? out : "-");

        p = out;
        *p = '\0';

        for (i = 0; i < nq; i++) {
            if (queries[i].key > 0xffffffff) {
                ref_die(&r, "lookup hash exceeds uint32_t");
            }

            val.data = queries[i].data;
            val.len = queries[i].len;
            found = ngx_str_rbtree_lookup(&tree, &val,
                                          (uint32_t) queries[i].key);
            append(&p, i ? "," : "",
                   found ? index_of(nodes, ne, &found->node, &sentinel) : 0);
        }

        ref_eq(&r, "lookup", r.f[4], nq ? out : "-");

        for (i = 0; i < ne; i++) {
            free(entries[i].data);
        }

        for (i = 0; i < nq; i++) {
            free(queries[i].data);
        }
    }

    free(out);

    return ref_close(&r);
}
