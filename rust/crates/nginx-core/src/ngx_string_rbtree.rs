//! Port of `ngx_str_rbtree_insert_value()` and `ngx_str_rbtree_lookup()`
//! from NGINX's `src/core/ngx_string.c`, on the real [`NgxRbtree`].
//!
//! An [`NgxStrRbtree`] is an `ngx_rbtree_t` whose nodes are
//! `ngx_str_node_t`: the tree arena holds the `ngx_rbtree_node_t` part and a
//! parallel vector holds each node's string (index 0 is the sentinel).
//! [`NgxStrRbtree::insert`] is `ngx_rbtree_insert()` with
//! `ngx_str_rbtree_insert_value()` as `tree->insert`, so the tree is
//! rebalanced exactly as in C; [`NgxStrRbtree::delete`] is
//! `ngx_rbtree_delete()`. Nodes are ordered by key, then string length,
//! then `ngx_memcmp` (unsigned bytes); equal triples go right. Tree keys are
//! `ngx_rbtree_key_t` (64-bit on the pinned target), lookup hashes `uint32_t`.
//!
//! [`NgxStrRbtree::insert_value`] is the bare callback (placement without
//! rebalancing), kept for the callback-level fixture.

use crate::ngx_rbtree::{NGX_RBTREE_SENTINEL, NgxRbtree, NgxRbtreeInsert};

/// `ngx_rbtree_t` of `ngx_str_node_t`.
#[derive(Clone, Debug)]
pub struct NgxStrRbtree {
    tree: NgxRbtree,
    strs: Vec<Vec<u8>>,
}

impl Default for NgxStrRbtree {
    fn default() -> Self {
        Self::new()
    }
}

/// The ordering of `ngx_str_rbtree_insert_value`: should `node` go left of
/// `temp`?
fn goes_left(tree: &NgxRbtree, strs: &[Vec<u8>], node: usize, temp: usize) -> bool {
    let (nk, tk) = (tree.node(node).key, tree.node(temp).key);

    if nk != tk {
        return nk < tk;
    }

    let (n, t) = (&strs[node], &strs[temp]);

    if n.len() != t.len() {
        return n.len() < t.len();
    }

    // ngx_memcmp(n->str.data, t->str.data, n->str.len) < 0
    n.as_slice() < t.as_slice()
}

impl NgxStrRbtree {
    /// `ngx_rbtree_init(tree, &sentinel, ngx_str_rbtree_insert_value)`.
    pub fn new() -> Self {
        Self {
            // The built-in kind is never used: inserts pass the string
            // callback explicitly.
            tree: NgxRbtree::new(NgxRbtreeInsert::Value),
            strs: vec![Vec::new()],
        }
    }

    /// Adds an unlinked `ngx_str_node_t` with this key and string.
    pub fn add_node(&mut self, key: u64, bytes: &[u8]) -> usize {
        let node = self.tree.add_node();
        self.tree.node_mut(node).key = key;
        self.strs.push(bytes.to_vec());
        node
    }

    pub fn tree(&self) -> &NgxRbtree {
        &self.tree
    }
    pub fn root(&self) -> usize {
        self.tree.root()
    }
    /// The string of a node (`str` of `ngx_str_node_t`).
    pub fn str(&self, node: usize) -> &[u8] {
        &self.strs[node]
    }

    /// `ngx_rbtree_insert()` with `ngx_str_rbtree_insert_value()`.
    pub fn insert(&mut self, node: usize) {
        let strs = &self.strs;
        self.tree.insert_with(node, |tree, temp, node| {
            tree.link_below(temp, node, |t, n, tp| goes_left(t, strs, n, tp));
        });
    }

    /// `ngx_str_rbtree_insert_value(temp, node, sentinel)` alone: links
    /// `node` below `temp` and colours it red, without rebalancing. On an
    /// empty tree use [`insert`](Self::insert), as C's `ngx_rbtree_insert`
    /// handles the first node without calling the callback.
    pub fn insert_value(&mut self, temp: usize, node: usize) {
        let strs = &self.strs;
        self.tree
            .link_below(temp, node, |t, n, tp| goes_left(t, strs, n, tp));
    }

    /// `ngx_rbtree_delete()`.
    pub fn delete(&mut self, node: usize) {
        self.tree.delete(node);
    }

    /// `ngx_str_rbtree_lookup(tree, val, hash)`: the first node on the search
    /// path with an equal (key, length, bytes) triple.
    pub fn lookup(&self, hash: u32, bytes: &[u8]) -> Option<usize> {
        let hash = u64::from(hash);
        let mut node = self.tree.root();

        while node != NGX_RBTREE_SENTINEL {
            let n = self.tree.node(node);
            let next =
                |left: bool| if left { n.left } else { n.right }.expect("linked node has children");

            if hash != n.key {
                node = next(hash < n.key);
                continue;
            }

            let s = &self.strs[node];

            if bytes.len() != s.len() {
                node = next(bytes.len() < s.len());
                continue;
            }

            match bytes.cmp(s.as_slice()) {
                std::cmp::Ordering::Less => node = next(true),
                std::cmp::Ordering::Greater => node = next(false),
                std::cmp::Ordering::Equal => return Some(node),
            }
        }

        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_bytes(value: &str) -> Vec<u8> {
        if value == "-" {
            return Vec::new();
        }
        value
            .as_bytes()
            .chunks_exact(2)
            .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
            .collect()
    }

    fn parse_items(value: &str) -> Vec<(u64, Vec<u8>)> {
        if value == "-" {
            return Vec::new();
        }
        value
            .split(';')
            .map(|part| {
                let (key, data) = part.split_once(':').unwrap();
                (u64::from_str_radix(key, 16).unwrap(), parse_bytes(data))
            })
            .collect()
    }

    /// Link as the old fixture writes it: NULL and the sentinel are both 0.
    fn zero_based(link: Option<usize>) -> usize {
        link.unwrap_or(NGX_RBTREE_SENTINEL)
    }

    /// Callback-level fixture: ngx_str_rbtree_insert_value() without
    /// rebalancing (first node through the empty-tree branch of
    /// ngx_rbtree_insert), then ngx_str_rbtree_lookup().
    #[test]
    fn insert_value_callback_matches_unmodified_c() {
        let fixtures = include_str!("../tests/fixtures/string_rbtree.tsv");
        assert_eq!(fixtures.lines().count(), 8192);
        for (case, line) in fixtures.lines().enumerate() {
            let cols: Vec<_> = line.split('\t').collect();
            assert_eq!(cols.len(), 5, "fixture {case}");
            let mut tree = NgxStrRbtree::new();
            for (i, (key, bytes)) in parse_items(cols[0]).iter().enumerate() {
                let node = tree.add_node(*key, bytes);
                if i == 0 {
                    tree.insert(node);
                } else {
                    let root = tree.root();
                    tree.insert_value(root, node);
                }
            }
            assert_eq!(tree.root().to_string(), cols[2], "root {case}");
            let topology = (1..tree.tree().node_count())
                .map(|i| {
                    let n = tree.tree().node(i);
                    format!(
                        "{},{},{},{}",
                        zero_based(n.parent),
                        zero_based(n.left),
                        zero_based(n.right),
                        n.color
                    )
                })
                .collect::<Vec<_>>()
                .join(";");
            assert_eq!(
                if topology.is_empty() { "-" } else { &topology },
                cols[3],
                "links {case}"
            );
            let hits = parse_items(cols[1])
                .iter()
                .map(|(hash, bytes)| {
                    tree.lookup(u32::try_from(*hash).unwrap(), bytes)
                        .unwrap_or(0)
                        .to_string()
                })
                .collect::<Vec<_>>()
                .join(",");
            assert_eq!(
                if hits.is_empty() { "-" } else { &hits },
                cols[4],
                "lookup {case}"
            );
        }
    }

    /// Full NGINX usage: ngx_rbtree_insert/ngx_rbtree_delete with the string
    /// callback, rebalancing included, and lookups in between.
    #[test]
    fn balanced_string_tree_matches_4096_original_c_traces() {
        let fixture = include_str!("../tests/fixtures/string_rbtree_balanced.tsv");
        let mut rows = 0;
        let mut hits = 0;

        for (case, line) in fixture.lines().enumerate() {
            let c: Vec<&str> = line.split('\t').collect();
            assert_eq!(c.len(), 5, "fields {case}");
            let n: usize = c[0].parse().unwrap();
            let mut tree = NgxStrRbtree::new();
            for _ in 1..n {
                tree.add_node(0, b"");
            }
            let mut out = Vec::new();

            for op in c[1].split(',') {
                let p: Vec<&str> = op.split(':').collect();
                let token = match p[0] {
                    "I" => {
                        let x: usize = p[1].parse().unwrap();
                        tree.tree.node_mut(x).key = p[2].parse().unwrap();
                        tree.strs[x] = parse_bytes(p[3]);
                        tree.insert(x);
                        tree.root().to_string()
                    }
                    "D" => {
                        tree.delete(p[1].parse().unwrap());
                        tree.root().to_string()
                    }
                    "L" => match tree.lookup(p[1].parse().unwrap(), &parse_bytes(p[2])) {
                        Some(x) => {
                            hits += 1;
                            x.to_string()
                        }
                        None => "-".to_string(),
                    },
                    other => panic!("unknown op {other} {case}"),
                };
                out.push(token);
            }

            assert_eq!(out.join(","), c[2], "outputs {case}");
            assert_eq!(tree.root().to_string(), c[3], "root {case}");
            let link = |l: Option<usize>| l.map_or_else(|| "N".to_string(), |i| i.to_string());
            let nodes = (0..tree.tree().node_count())
                .map(|i| {
                    let x = tree.tree().node(i);
                    format!(
                        "{},{},{},{},{}",
                        link(x.parent),
                        link(x.left),
                        link(x.right),
                        x.color,
                        x.key
                    )
                })
                .collect::<Vec<_>>()
                .join(";");
            assert_eq!(nodes, c[4], "nodes {case}");
            rows += 1;
        }

        assert_eq!(rows, 4096);
        assert!(hits > 5000, "fixture must exercise successful lookups");
    }

    #[test]
    fn preserves_duplicates_binary_bytes_and_empty_strings() {
        let mut tree = NgxStrRbtree::new();
        assert_eq!(tree.lookup(7, b""), None);
        let a = tree.add_node(7, b"a\0b");
        let b = tree.add_node(7, b"a\0b");
        let c = tree.add_node(7, b"");
        for x in [a, b, c] {
            tree.insert(x);
        }
        let found = tree.lookup(7, b"a\0b").unwrap();
        assert!(found == a || found == b);
        assert_eq!(tree.lookup(7, b""), Some(c));
        assert_eq!(tree.str(b), b"a\0b");
        tree.delete(found);
        assert_eq!(
            tree.lookup(7, b"a\0b"),
            Some(if found == a { b } else { a })
        );
    }

    #[test]
    fn distinguishes_u64_tree_keys_from_u32_lookup_hashes() {
        let mut tree = NgxStrRbtree::new();
        let a = tree.add_node(1u64 << 32, b"x");
        let b = tree.add_node(0, b"x");
        tree.insert(a);
        tree.insert(b);
        assert_eq!(tree.lookup(0, b"x"), Some(b));
        assert_eq!(tree.lookup(0, b"y"), None);
    }
}
