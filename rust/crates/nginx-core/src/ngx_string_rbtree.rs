//! Index-based port of `ngx_str_rbtree_insert_value()` and
//! `ngx_str_rbtree_lookup()` in NGINX's `src/core/ngx_string.c`.
//!
//! These two functions implement **string-aware binary-tree insertion and
//! lookup**. In the C server `ngx_rbtree_insert()` subsequently rebalances
//! the tree. Rebalancing, deletion, pool ownership and node pointer stability
//! belong to `ngx_rbtree.c` and are NOT implemented by this isolated adapter.
//! NGINX orders nodes by key, string length, then unsigned byte lexicography;
//! duplicate triples are inserted to the right. Keys are `ngx_uint_t`
//! (64-bit on the pinned Linux x86_64 target), while lookup hashes are u32.
//! On valid inputs differential fixtures match the two *unmodified* C
//! functions, including link identities, color, and lookup target indices.

use std::cmp::Ordering;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NgxStrNode {
    pub key: u64,
    pub bytes: Vec<u8>,
    /// Zero-based parent index; None is the NGINX sentinel / root's NULL.
    pub parent: Option<usize>,
    pub left: Option<usize>,
    pub right: Option<usize>,
    /// C insertion marks non-root nodes red; root starts black.
    pub red: bool,
}

#[derive(Debug, Default)]
pub struct NgxStrRbTree {
    nodes: Vec<NgxStrNode>,
    root: Option<usize>,
}

fn compare(key: u64, bytes: &[u8], node: &NgxStrNode) -> Ordering {
    key.cmp(&node.key)
        .then_with(|| bytes.len().cmp(&node.bytes.len()))
        .then_with(|| bytes.cmp(&node.bytes))
}

impl NgxStrRbTree {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn root(&self) -> Option<usize> {
        self.root
    }

    pub fn nodes(&self) -> &[NgxStrNode] {
        &self.nodes
    }

    /// Insert a newly owned byte string, returning its zero-based node index.
    /// This models the original insertion callback only: no rebalancing occurs.
    /// The eventual core rbtree port must provide rotation-aware integration.
    pub fn insert(&mut self, key: u64, bytes: &[u8]) -> usize {
        let index = self.nodes.len();
        self.nodes.push(NgxStrNode {
            key,
            bytes: bytes.to_vec(),
            parent: None,
            left: None,
            right: None,
            red: true,
        });

        let Some(mut current) = self.root else {
            self.root = Some(index);
            self.nodes[index].red = false;
            return index;
        };

        loop {
            let go_left = compare(key, bytes, &self.nodes[current]) == Ordering::Less;
            let next = if go_left {
                self.nodes[current].left
            } else {
                self.nodes[current].right
            };
            if let Some(next_index) = next {
                current = next_index;
                continue;
            }
            if go_left {
                self.nodes[current].left = Some(index);
            } else {
                self.nodes[current].right = Some(index);
            }
            self.nodes[index].parent = Some(current);
            return index;
        }
    }

    /// Look up by 32-bit NGINX string hash and exact, length-aware byte value.
    /// A duplicate triple matches the first node encountered on the search
    /// path, as in the original C. NUL has no terminating-string semantics.
    pub fn lookup(&self, hash: u32, bytes: &[u8]) -> Option<usize> {
        let mut current = self.root;
        while let Some(index) = current {
            let node = &self.nodes[index];
            match compare(u64::from(hash), bytes, node) {
                Ordering::Less => current = node.left,
                Ordering::Greater => current = node.right,
                Ordering::Equal => return Some(index),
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

    fn one_based(idx: Option<usize>) -> usize {
        idx.map_or(0, |v| v + 1)
    }

    #[test]
    fn matches_unmodified_original_nginx_c() {
        let fixtures = include_str!("../tests/fixtures/string_rbtree.tsv");
        assert_eq!(fixtures.lines().count(), 8192);
        for (case, line) in fixtures.lines().enumerate() {
            let cols: Vec<_> = line.split('\t').collect();
            assert_eq!(cols.len(), 5, "fixture {case}");
            let entries = parse_items(cols[0]);
            let queries = parse_items(cols[1]);
            let root_expected: usize = cols[2].parse().unwrap();
            let shape_expected = cols[3];
            let hits_expected = cols[4];
            let mut tree = NgxStrRbTree::new();
            for (key, bytes) in &entries {
                tree.insert(*key, bytes);
            }
            assert_eq!(one_based(tree.root()), root_expected, "root {case}");
            let topology = tree
                .nodes()
                .iter()
                .map(|n| {
                    format!(
                        "{},{},{},{}",
                        one_based(n.parent),
                        one_based(n.left),
                        one_based(n.right),
                        u8::from(n.red)
                    )
                })
                .collect::<Vec<_>>()
                .join(";");
            assert_eq!(
                if topology.is_empty() { "-" } else { &topology },
                shape_expected,
                "links {case}"
            );
            let hits = queries
                .iter()
                .map(|(hash, bytes)| one_based(tree.lookup(u32::try_from(*hash).unwrap(), bytes)))
                .map(|n| n.to_string())
                .collect::<Vec<_>>()
                .join(",");
            assert_eq!(
                if hits.is_empty() { "-" } else { &hits },
                hits_expected,
                "lookup {case}"
            );
        }
    }

    #[test]
    fn preserves_duplicates_binary_bytes_and_empty_strings() {
        let mut tree = NgxStrRbTree::new();
        assert_eq!(tree.lookup(7, b""), None);
        let a = tree.insert(7, b"a\0b");
        let b = tree.insert(7, b"a\0b");
        let c = tree.insert(7, b"");
        assert_eq!(tree.lookup(7, b"a\0b"), Some(a));
        assert_eq!(tree.lookup(7, b""), Some(c));
        assert_eq!(tree.nodes()[b].parent, Some(a));
        assert!(tree.nodes()[b].red);
        assert!(!tree.nodes()[a].red);
    }

    #[test]
    fn distinguishes_u64_tree_keys_from_u32_lookup_hashes() {
        let mut tree = NgxStrRbTree::new();
        let a = tree.insert(1u64 << 32, b"x");
        let b = tree.insert(0, b"x");
        assert_eq!(tree.root(), Some(a));
        assert_eq!(tree.lookup(0, b"x"), Some(b));
        assert_eq!(tree.lookup(0, b"y"), None);
    }
}
