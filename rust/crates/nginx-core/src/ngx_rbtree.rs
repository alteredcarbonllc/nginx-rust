//! Port of NGINX `src/core/ngx_rbtree.c` and `ngx_rbtree.h`.
//!
//! The tree lives in an arena of [`NgxRbtreeNode`]s and pointers become node
//! indices; index 0 is the sentinel, created black by [`NgxRbtree::new`].
//! Every routine is a line-by-line transcription of the C code, so it
//! touches the same fields of the same nodes, including the parts that are
//! easy to "fix" by accident:
//!
//! - the sentinel is a real, writable node: `delete` stores into its
//!   `parent` and the delete fixup reads it back;
//! - `delete` clears the removed node's links (`None` = C NULL) and key,
//!   the always-compiled "DEBUG stuff";
//! - `tree->insert` is a callback: [`NgxRbtreeInsert::Value`] is
//!   `ngx_rbtree_insert_value`, [`NgxRbtreeInsert::Timer`] is
//!   `ngx_rbtree_insert_timer_value` (wrapping `key - temp.key` compared as
//!   signed), and [`NgxRbtree::insert_with`] accepts any other placement
//!   function, e.g. `ngx_str_rbtree_insert_value`.
//!
//! Inputs outside the C contract (inserting a node that is already linked,
//! deleting or stepping from a node that is not in the tree) corrupt the
//! tree logically, as in C, or panic on a `None` link where C would
//! dereference NULL. No `unsafe` is used.

/// `ngx_rbtree_key_t` on the pinned 64-bit target.
pub type NgxRbtreeKey = u64;

/// Index of the sentinel node.
pub const NGX_RBTREE_SENTINEL: usize = 0;

/// One `ngx_rbtree_node_t`; links are node indices, `None` is NULL.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NgxRbtreeNode {
    pub key: NgxRbtreeKey,
    pub left: Option<usize>,
    pub right: Option<usize>,
    pub parent: Option<usize>,
    /// 1 = red, 0 = black.
    pub color: u8,
    pub data: u8,
}

/// The built-in `tree->insert` callbacks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NgxRbtreeInsert {
    /// `ngx_rbtree_insert_value`.
    Value,
    /// `ngx_rbtree_insert_timer_value`.
    Timer,
}

/// `ngx_rbtree_t` together with the arena holding its nodes.
#[derive(Clone, Debug)]
pub struct NgxRbtree {
    nodes: Vec<NgxRbtreeNode>,
    root: usize,
    insert: NgxRbtreeInsert,
}

impl NgxRbtree {
    /// `ngx_rbtree_init`: a black sentinel at index 0 and an empty tree.
    pub fn new(insert: NgxRbtreeInsert) -> Self {
        Self {
            nodes: vec![NgxRbtreeNode::default()],
            root: NGX_RBTREE_SENTINEL,
            insert,
        }
    }

    /// Adds a zero-filled, unlinked node and returns its index.
    pub fn add_node(&mut self) -> usize {
        self.nodes.push(NgxRbtreeNode::default());
        self.nodes.len() - 1
    }

    /// Number of nodes in the arena, the sentinel included.
    pub fn node_count(&self) -> usize {
        self.nodes.len()
    }
    pub fn node(&self, i: usize) -> &NgxRbtreeNode {
        &self.nodes[i]
    }
    pub fn node_mut(&mut self, i: usize) -> &mut NgxRbtreeNode {
        &mut self.nodes[i]
    }
    pub fn root(&self) -> usize {
        self.root
    }
    pub fn sentinel(&self) -> usize {
        NGX_RBTREE_SENTINEL
    }
    pub fn is_empty(&self) -> bool {
        self.root == NGX_RBTREE_SENTINEL
    }

    fn left(&self, i: usize) -> usize {
        self.nodes[i].left.expect("NULL left link")
    }
    fn right(&self, i: usize) -> usize {
        self.nodes[i].right.expect("NULL right link")
    }
    fn parent(&self, i: usize) -> usize {
        self.nodes[i].parent.expect("NULL parent link")
    }
    fn is_red(&self, i: usize) -> bool {
        self.nodes[i].color != 0
    }
    fn red(&mut self, i: usize) {
        self.nodes[i].color = 1;
    }
    fn black(&mut self, i: usize) {
        self.nodes[i].color = 0;
    }

    /// `ngx_rbtree_min(node, sentinel)`.
    pub fn min(&self, mut node: usize) -> usize {
        while self.left(node) != NGX_RBTREE_SENTINEL {
            node = self.left(node);
        }
        node
    }

    /// `ngx_rbtree_insert` with the tree's built-in insert callback.
    pub fn insert(&mut self, node: usize) {
        let kind = self.insert;
        self.insert_with(node, |tree, temp, node| match kind {
            NgxRbtreeInsert::Value => tree.insert_value(temp, node),
            NgxRbtreeInsert::Timer => tree.insert_timer_value(temp, node),
        });
    }

    /// `ngx_rbtree_insert` with a caller-supplied `tree->insert` that must
    /// link `node` below `temp` as the C callbacks do (`temp` is the root).
    pub fn insert_with<F>(&mut self, mut node: usize, place: F)
    where
        F: FnOnce(&mut Self, usize, usize),
    {
        let sentinel = NGX_RBTREE_SENTINEL;

        if self.root == sentinel {
            self.nodes[node].parent = None;
            self.nodes[node].left = Some(sentinel);
            self.nodes[node].right = Some(sentinel);
            self.black(node);
            self.root = node;
            return;
        }

        place(self, self.root, node);

        while node != self.root && self.is_red(self.parent(node)) {
            let parent = self.parent(node);
            let grand = self.parent(parent);

            if parent == self.left(grand) {
                let temp = self.right(grand);

                if self.is_red(temp) {
                    self.black(parent);
                    self.black(temp);
                    self.red(grand);
                    node = grand;
                } else {
                    if node == self.right(parent) {
                        node = parent;
                        self.left_rotate(node);
                    }

                    let parent = self.parent(node);
                    let grand = self.parent(parent);
                    self.black(parent);
                    self.red(grand);
                    self.right_rotate(grand);
                }
            } else {
                let temp = self.left(grand);

                if self.is_red(temp) {
                    self.black(parent);
                    self.black(temp);
                    self.red(grand);
                    node = grand;
                } else {
                    if node == self.left(parent) {
                        node = parent;
                        self.right_rotate(node);
                    }

                    let parent = self.parent(node);
                    let grand = self.parent(parent);
                    self.black(parent);
                    self.red(grand);
                    self.left_rotate(grand);
                }
            }
        }

        let root = self.root;
        self.black(root);
    }

    /// Links `node` at the empty child slot found by `go_left`, as the tail
    /// of every C insert callback does.
    pub fn link_below<F>(&mut self, mut temp: usize, node: usize, mut go_left: F)
    where
        F: FnMut(&Self, usize, usize) -> bool,
    {
        let sentinel = NGX_RBTREE_SENTINEL;

        loop {
            let left = go_left(self, node, temp);
            let next = if left {
                self.left(temp)
            } else {
                self.right(temp)
            };

            if next == sentinel {
                if left {
                    self.nodes[temp].left = Some(node);
                } else {
                    self.nodes[temp].right = Some(node);
                }
                break;
            }

            temp = next;
        }

        self.nodes[node].parent = Some(temp);
        self.nodes[node].left = Some(sentinel);
        self.nodes[node].right = Some(sentinel);
        self.red(node);
    }

    /// `ngx_rbtree_insert_value`: smaller keys go left, equal keys right.
    pub fn insert_value(&mut self, temp: usize, node: usize) {
        self.link_below(temp, node, |tree, node, temp| {
            tree.nodes[node].key < tree.nodes[temp].key
        });
    }

    /// `ngx_rbtree_insert_timer_value`: compares `node.key - temp.key` as a
    /// signed value, so keys that wrapped around stay ordered.
    pub fn insert_timer_value(&mut self, temp: usize, node: usize) {
        self.link_below(temp, node, |tree, node, temp| {
            (tree.nodes[node].key.wrapping_sub(tree.nodes[temp].key) as i64) < 0
        });
    }

    /// `ngx_rbtree_delete`.
    pub fn delete(&mut self, node: usize) {
        let sentinel = NGX_RBTREE_SENTINEL;
        let (subst, mut temp);

        if self.left(node) == sentinel {
            temp = self.right(node);
            subst = node;
        } else if self.right(node) == sentinel {
            temp = self.left(node);
            subst = node;
        } else {
            subst = self.min(self.right(node));
            temp = self.right(subst);
        }

        if subst == self.root {
            self.root = temp;
            self.black(temp);
            self.clear(node);
            return;
        }

        let red = self.is_red(subst);
        let subst_parent = self.parent(subst);

        if subst == self.left(subst_parent) {
            self.nodes[subst_parent].left = Some(temp);
        } else {
            self.nodes[subst_parent].right = Some(temp);
        }

        if subst == node {
            self.nodes[temp].parent = self.nodes[subst].parent;
        } else {
            if self.parent(subst) == node {
                self.nodes[temp].parent = Some(subst);
            } else {
                self.nodes[temp].parent = self.nodes[subst].parent;
            }

            self.nodes[subst].left = self.nodes[node].left;
            self.nodes[subst].right = self.nodes[node].right;
            self.nodes[subst].parent = self.nodes[node].parent;
            self.nodes[subst].color = self.nodes[node].color;

            if node == self.root {
                self.root = subst;
            } else {
                let parent = self.parent(node);
                if node == self.left(parent) {
                    self.nodes[parent].left = Some(subst);
                } else {
                    self.nodes[parent].right = Some(subst);
                }
            }

            let l = self.left(subst);
            if l != sentinel {
                self.nodes[l].parent = Some(subst);
            }

            let r = self.right(subst);
            if r != sentinel {
                self.nodes[r].parent = Some(subst);
            }
        }

        self.clear(node);

        if red {
            return;
        }

        while temp != self.root && !self.is_red(temp) {
            let parent = self.parent(temp);

            if temp == self.left(parent) {
                let mut w = self.right(parent);

                if self.is_red(w) {
                    self.black(w);
                    self.red(parent);
                    self.left_rotate(parent);
                    w = self.right(self.parent(temp));
                }

                if !self.is_red(self.left(w)) && !self.is_red(self.right(w)) {
                    self.red(w);
                    temp = self.parent(temp);
                } else {
                    if !self.is_red(self.right(w)) {
                        let wl = self.left(w);
                        self.black(wl);
                        self.red(w);
                        self.right_rotate(w);
                        w = self.right(self.parent(temp));
                    }

                    let parent = self.parent(temp);
                    self.nodes[w].color = self.nodes[parent].color;
                    self.black(parent);
                    let wr = self.right(w);
                    self.black(wr);
                    self.left_rotate(parent);
                    temp = self.root;
                }
            } else {
                let mut w = self.left(parent);

                if self.is_red(w) {
                    self.black(w);
                    self.red(parent);
                    self.right_rotate(parent);
                    w = self.left(self.parent(temp));
                }

                if !self.is_red(self.left(w)) && !self.is_red(self.right(w)) {
                    self.red(w);
                    temp = self.parent(temp);
                } else {
                    if !self.is_red(self.left(w)) {
                        let wr = self.right(w);
                        self.black(wr);
                        self.red(w);
                        self.left_rotate(w);
                        w = self.left(self.parent(temp));
                    }

                    let parent = self.parent(temp);
                    self.nodes[w].color = self.nodes[parent].color;
                    self.black(parent);
                    let wl = self.left(w);
                    self.black(wl);
                    self.right_rotate(parent);
                    temp = self.root;
                }
            }
        }

        self.black(temp);
    }

    /// The "DEBUG stuff" at the end of the C delete: always compiled.
    fn clear(&mut self, node: usize) {
        let n = &mut self.nodes[node];
        n.left = None;
        n.right = None;
        n.parent = None;
        n.key = 0;
    }

    fn left_rotate(&mut self, node: usize) {
        let sentinel = NGX_RBTREE_SENTINEL;
        let temp = self.right(node);
        self.nodes[node].right = self.nodes[temp].left;

        let tl = self.left(temp);
        if tl != sentinel {
            self.nodes[tl].parent = Some(node);
        }

        self.nodes[temp].parent = self.nodes[node].parent;

        if node == self.root {
            self.root = temp;
        } else {
            let parent = self.parent(node);
            if node == self.left(parent) {
                self.nodes[parent].left = Some(temp);
            } else {
                self.nodes[parent].right = Some(temp);
            }
        }

        self.nodes[temp].left = Some(node);
        self.nodes[node].parent = Some(temp);
    }

    fn right_rotate(&mut self, node: usize) {
        let sentinel = NGX_RBTREE_SENTINEL;
        let temp = self.left(node);
        self.nodes[node].left = self.nodes[temp].right;

        let tr = self.right(temp);
        if tr != sentinel {
            self.nodes[tr].parent = Some(node);
        }

        self.nodes[temp].parent = self.nodes[node].parent;

        if node == self.root {
            self.root = temp;
        } else {
            let parent = self.parent(node);
            if node == self.right(parent) {
                self.nodes[parent].right = Some(temp);
            } else {
                self.nodes[parent].left = Some(temp);
            }
        }

        self.nodes[temp].right = Some(node);
        self.nodes[node].parent = Some(temp);
    }

    /// `ngx_rbtree_next`: the in-order successor, `None` after the last.
    pub fn next(&self, mut node: usize) -> Option<usize> {
        let sentinel = NGX_RBTREE_SENTINEL;

        if self.right(node) != sentinel {
            return Some(self.min(self.right(node)));
        }

        let root = self.root;

        loop {
            let parent = self.nodes[node].parent;

            if node == root {
                return None;
            }

            let parent = parent.expect("NULL parent link");

            if node == self.left(parent) {
                return Some(parent);
            }

            node = parent;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dump(tree: &NgxRbtree) -> String {
        let link = |l: Option<usize>| l.map_or_else(|| "N".to_string(), |i| i.to_string());
        (0..tree.node_count())
            .map(|i| {
                let n = tree.node(i);
                format!(
                    "{},{},{},{},{:x}",
                    link(n.parent),
                    link(n.left),
                    link(n.right),
                    n.color,
                    n.key
                )
            })
            .collect::<Vec<_>>()
            .join(";")
    }

    #[test]
    fn matches_4096_original_c_rbtree_traces() {
        let fixture = include_str!("../tests/fixtures/rbtree.tsv");
        let mut rows = 0;
        let mut deletes = 0;

        for (case, line) in fixture.lines().enumerate() {
            let c: Vec<&str> = line.split('\t').collect();
            assert_eq!(c.len(), 6, "fields {case}");
            let kind = match c[0] {
                "value" => NgxRbtreeInsert::Value,
                "timer" => NgxRbtreeInsert::Timer,
                other => panic!("insert function {other} {case}"),
            };
            let n: usize = c[1].parse().unwrap();
            let mut tree = NgxRbtree::new(kind);
            for _ in 1..n {
                tree.add_node();
            }

            let mut out = Vec::new();

            for op in c[2].split(',') {
                let p: Vec<&str> = op.split(':').collect();
                let token = match p[0] {
                    "I" => {
                        let x: usize = p[1].parse().unwrap();
                        tree.node_mut(x).key = u64::from_str_radix(p[2], 16).unwrap();
                        tree.insert(x);
                        tree.root().to_string()
                    }
                    "D" => {
                        deletes += 1;
                        tree.delete(p[1].parse().unwrap());
                        tree.root().to_string()
                    }
                    "N" => tree
                        .next(p[1].parse().unwrap())
                        .map_or_else(|| "-".to_string(), |i| i.to_string()),
                    "M" => {
                        if tree.is_empty() {
                            "-".to_string()
                        } else {
                            tree.min(tree.root()).to_string()
                        }
                    }
                    other => panic!("unknown op {other} {case}"),
                };
                out.push(token);
            }

            assert_eq!(out.join(","), c[3], "outputs {case}");
            assert_eq!(tree.root().to_string(), c[4], "root {case}");
            assert_eq!(dump(&tree), c[5], "nodes {case}");
            rows += 1;
        }

        assert_eq!(rows, 4096);
        assert!(deletes > 100_000, "fixture must exercise deletes");
    }

    /// Red-black invariants on a valid tree; returns the black height.
    fn check(tree: &NgxRbtree, node: usize) -> usize {
        if node == NGX_RBTREE_SENTINEL {
            return 1;
        }
        let n = tree.node(node);
        let (l, r) = (n.left.unwrap(), n.right.unwrap());
        if n.color == 1 {
            assert_eq!(tree.node(l).color, 0, "red node with red child");
            assert_eq!(tree.node(r).color, 0, "red node with red child");
        }
        for child in [l, r] {
            if child != NGX_RBTREE_SENTINEL {
                assert_eq!(tree.node(child).parent, Some(node));
            }
        }
        let (hl, hr) = (check(tree, l), check(tree, r));
        assert_eq!(hl, hr, "black height");
        hl + usize::from(n.color == 0)
    }

    #[test]
    fn stays_balanced_and_sorted_through_inserts_and_deletes() {
        let mut tree = NgxRbtree::new(NgxRbtreeInsert::Value);
        let nodes: Vec<usize> = (0..200).map(|_| tree.add_node()).collect();
        for (i, &x) in nodes.iter().enumerate() {
            tree.node_mut(x).key = (i as u64 * 7919) % 211;
            tree.insert(x);
            check(&tree, tree.root());
        }
        for &x in nodes.iter().step_by(3) {
            tree.delete(x);
            check(&tree, tree.root());
        }
        let mut keys = Vec::new();
        let mut q = Some(tree.min(tree.root()));
        while let Some(x) = q {
            keys.push(tree.node(x).key);
            q = tree.next(x);
        }
        assert!(keys.windows(2).all(|w| w[0] <= w[1]));
        assert_eq!(keys.len(), 200 - 67);
    }

    #[test]
    fn timer_order_survives_key_wraparound() {
        let mut tree = NgxRbtree::new(NgxRbtreeInsert::Timer);
        let keys = [u64::MAX - 2, u64::MAX, 1, 3, u64::MAX - 1, 0];
        for k in keys {
            let x = tree.add_node();
            tree.node_mut(x).key = k;
            tree.insert(x);
        }
        let mut order = Vec::new();
        let mut q = Some(tree.min(tree.root()));
        while let Some(x) = q {
            order.push(tree.node(x).key);
            q = tree.next(x);
        }
        assert_eq!(order, vec![u64::MAX - 2, u64::MAX - 1, u64::MAX, 0, 1, 3]);
    }

    #[test]
    fn delete_writes_the_sentinel_parent_and_clears_the_node() {
        let mut tree = NgxRbtree::new(NgxRbtreeInsert::Value);
        let a = tree.add_node();
        let b = tree.add_node();
        tree.node_mut(a).key = 1;
        tree.node_mut(b).key = 2;
        tree.insert(a);
        tree.insert(b);
        tree.delete(b);
        assert_eq!(tree.node(NGX_RBTREE_SENTINEL).parent, Some(a));
        assert_eq!(
            tree.node(b),
            &NgxRbtreeNode {
                color: 1,
                ..Default::default()
            }
        );
    }
}
