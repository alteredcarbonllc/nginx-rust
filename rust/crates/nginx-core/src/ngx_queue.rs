//! Port of NGINX `src/core/ngx_queue.c` and the `ngx_queue.h` macros.
//!
//! NGINX queues are intrusive circular doubly linked lists: an
//! `ngx_queue_t { prev, next }` link is embedded in each element, and a
//! separate link is the head (sentinel). Here every link is a node of an
//! [`NgxQueueArena`] and pointers become node indices. Each method is a
//! literal transcription of the corresponding macro, so it rewires exactly
//! the same links as C for *any* input, including the unusual ones:
//!
//! - `remove` leaves the removed node's own links unchanged (default build,
//!   `NGX_DEBUG` off; the debug build sets them to NULL and is not modeled);
//! - `add(h, n)` with an empty `n` leaves `h` intact but sets `n.prev` to
//!   `h`'s last node, so `n` is no longer an empty queue;
//! - `middle` and `sort` follow links until they reach the head; on a
//!   malformed queue they may not terminate, as in C.
//!
//! Indices out of range panic (slice indexing); nothing is unsafe.
//! `ngx_queue_data` has no equivalent: callers map node indices to their own
//! data.

/// Links of one node (`ngx_queue_t`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NgxQueueLink {
    pub prev: usize,
    pub next: usize,
}

/// Arena of queue links; heads and elements are both nodes.
#[derive(Clone, Debug, Default)]
pub struct NgxQueueArena {
    links: Vec<NgxQueueLink>,
}

impl NgxQueueArena {
    /// `n` nodes, each self-linked (`ngx_queue_init` for every node).
    pub fn new(n: usize) -> Self {
        Self {
            links: (0..n).map(|i| NgxQueueLink { prev: i, next: i }).collect(),
        }
    }

    /// Adds one self-linked node and returns its index.
    pub fn add_node(&mut self) -> usize {
        let i = self.links.len();
        self.links.push(NgxQueueLink { prev: i, next: i });
        i
    }

    pub fn len(&self) -> usize {
        self.links.len()
    }
    pub fn is_empty(&self) -> bool {
        self.links.is_empty()
    }
    pub fn link(&self, q: usize) -> NgxQueueLink {
        self.links[q]
    }

    /// `ngx_queue_init(q)`.
    pub fn init(&mut self, q: usize) {
        self.links[q] = NgxQueueLink { prev: q, next: q };
    }

    /// `ngx_queue_empty(h)`.
    pub fn queue_empty(&self, h: usize) -> bool {
        h == self.links[h].prev
    }

    /// `ngx_queue_insert_head(h, x)`, also `ngx_queue_insert_after`.
    pub fn insert_head(&mut self, h: usize, x: usize) {
        self.links[x].next = self.links[h].next;
        let n = self.links[x].next;
        self.links[n].prev = x;
        self.links[x].prev = h;
        self.links[h].next = x;
    }

    /// `ngx_queue_insert_after` (alias of `insert_head`).
    pub fn insert_after(&mut self, q: usize, x: usize) {
        self.insert_head(q, x);
    }

    /// `ngx_queue_insert_tail(h, x)`, also `ngx_queue_insert_before`.
    pub fn insert_tail(&mut self, h: usize, x: usize) {
        self.links[x].prev = self.links[h].prev;
        let p = self.links[x].prev;
        self.links[p].next = x;
        self.links[x].next = h;
        self.links[h].prev = x;
    }

    /// `ngx_queue_insert_before` (alias of `insert_tail`).
    pub fn insert_before(&mut self, q: usize, x: usize) {
        self.insert_tail(q, x);
    }

    /// `ngx_queue_head(h)`.
    pub fn head(&self, h: usize) -> usize {
        self.links[h].next
    }
    /// `ngx_queue_last(h)`.
    pub fn last(&self, h: usize) -> usize {
        self.links[h].prev
    }
    /// `ngx_queue_sentinel(h)`.
    pub fn sentinel(&self, h: usize) -> usize {
        h
    }
    /// `ngx_queue_next(q)`.
    pub fn next(&self, q: usize) -> usize {
        self.links[q].next
    }
    /// `ngx_queue_prev(q)`.
    pub fn prev(&self, q: usize) -> usize {
        self.links[q].prev
    }

    /// `ngx_queue_remove(x)` without `NGX_DEBUG`: `x` keeps its links.
    pub fn remove(&mut self, x: usize) {
        let NgxQueueLink { prev, next } = self.links[x];
        self.links[next].prev = prev;
        self.links[prev].next = next;
    }

    /// `ngx_queue_split(h, q, n)`: moves `q` .. last of `h` into `n`.
    pub fn split(&mut self, h: usize, q: usize, n: usize) {
        self.links[n].prev = self.links[h].prev;
        let p = self.links[n].prev;
        self.links[p].next = n;
        self.links[n].next = q;
        self.links[h].prev = self.links[q].prev;
        let p = self.links[h].prev;
        self.links[p].next = h;
        self.links[q].prev = n;
    }

    /// `ngx_queue_add(h, n)`: appends the elements of `n` to `h`.
    pub fn add(&mut self, h: usize, n: usize) {
        let h_prev = self.links[h].prev;
        self.links[h_prev].next = self.links[n].next;
        let n_next = self.links[n].next;
        self.links[n_next].prev = self.links[h].prev;
        self.links[h].prev = self.links[n].prev;
        let p = self.links[h].prev;
        self.links[p].next = h;
    }

    /// `ngx_queue_middle`: the middle element for an odd count, the first
    /// element of the second half otherwise; the head for an empty queue.
    pub fn middle(&self, h: usize) -> usize {
        let mut middle = self.head(h);

        if middle == self.last(h) {
            return middle;
        }

        let mut next = self.head(h);

        loop {
            middle = self.next(middle);
            next = self.next(next);

            if next == self.last(h) {
                return middle;
            }

            next = self.next(next);

            if next == self.last(h) {
                return middle;
            }
        }
    }

    /// `ngx_queue_sort`: the C stable merge sort, with the same comparator
    /// calls in the same order. `cmp(a, b) <= 0` keeps `a` before `b`.
    ///
    /// C keeps the temporary `tail` head on the stack; here it is a node
    /// appended to the arena for the duration of each level and removed
    /// again, so the arena's visible nodes and their indices are unchanged.
    pub fn sort<F>(&mut self, h: usize, cmp: &mut F)
    where
        F: FnMut(usize, usize) -> i64,
    {
        let q = self.head(h);

        if q == self.last(h) {
            return;
        }

        let q = self.middle(h);
        let tail = self.add_node();

        self.split(h, q, tail);
        self.sort(h, cmp);
        self.sort(tail, cmp);
        self.merge(h, tail, cmp);

        // After the merge no visible node links to `tail`.
        let removed = self.links.pop();
        debug_assert!(removed.is_some());
        debug_assert_eq!(self.links.len(), tail);
    }

    fn merge<F>(&mut self, queue: usize, tail: usize, cmp: &mut F)
    where
        F: FnMut(usize, usize) -> i64,
    {
        let mut q1 = self.head(queue);
        let mut q2 = self.head(tail);

        loop {
            if q1 == self.sentinel(queue) {
                self.add(queue, tail);
                break;
            }

            if q2 == self.sentinel(tail) {
                break;
            }

            if cmp(q1, q2) <= 0 {
                q1 = self.next(q1);
                continue;
            }

            self.remove(q2);
            self.insert_before(q1, q2);

            q2 = self.head(tail);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEADS: usize = 3;

    fn links(arena: &NgxQueueArena) -> String {
        (0..arena.len())
            .map(|i| {
                let l = arena.link(i);
                format!("{}:{}", l.prev, l.next)
            })
            .collect::<Vec<_>>()
            .join(";")
    }

    #[test]
    fn matches_4096_original_c_queue_traces() {
        let fixture = include_str!("../tests/fixtures/queue.tsv");
        let mut rows = 0;
        let mut long_sorts = 0;

        for (case, line) in fixture.lines().enumerate() {
            let c: Vec<&str> = line.split('\t').collect();
            assert_eq!(c.len(), 5, "fields {case}");
            let n: usize = c[0].parse().unwrap();
            let mut keys = vec![0_i64; HEADS + n];
            if c[1] != "-" {
                for (i, k) in c[1].split(',').enumerate() {
                    keys[HEADS + i] = k.parse().unwrap();
                }
            }

            let mut arena = NgxQueueArena::new(HEADS + n);
            let mut out = Vec::new();

            for op in c[2].split(',') {
                let p: Vec<&str> = op.split(':').collect();
                let a = |i: usize| p[i].parse::<usize>().unwrap();

                let token = match p[0] {
                    "I" => {
                        arena.init(a(1));
                        "-".to_string()
                    }
                    "H" => {
                        arena.insert_head(a(1), a(2));
                        "-".to_string()
                    }
                    "T" => {
                        arena.insert_tail(a(1), a(2));
                        "-".to_string()
                    }
                    "R" => {
                        arena.remove(a(1));
                        "-".to_string()
                    }
                    "S" => {
                        arena.split(a(1), a(2), a(3));
                        "-".to_string()
                    }
                    "D" => {
                        arena.add(a(1), a(2));
                        "-".to_string()
                    }
                    "E" => if arena.queue_empty(a(1)) { "1" } else { "0" }.to_string(),
                    "M" => arena.middle(a(1)).to_string(),
                    "O" => {
                        let mut calls = 0_usize;
                        arena.sort(a(1), &mut |x, y| {
                            calls += 1;
                            keys[x] - keys[y]
                        });
                        if calls >= 10 {
                            long_sorts += 1;
                        }
                        calls.to_string()
                    }
                    other => panic!("unknown op {other} {case}"),
                };
                out.push(token);
            }

            assert_eq!(out.join(","), c[3], "outputs {case}");
            assert_eq!(links(&arena), c[4], "links {case}");
            assert_eq!(arena.len(), HEADS + n, "temporary nodes left {case}");
            rows += 1;
        }

        assert_eq!(rows, 4096);
        assert!(long_sorts > 500, "fixture must exercise long sorts");
    }

    fn collect(arena: &NgxQueueArena, h: usize) -> Vec<usize> {
        let mut v = Vec::new();
        let mut q = arena.head(h);
        while q != h {
            v.push(q);
            q = arena.next(q);
        }
        v
    }

    #[test]
    fn sort_is_stable() {
        let mut arena = NgxQueueArena::new(1 + 8);
        let keys = [0, 2, 1, 2, 1, 0, 2, 1, 0];
        for x in 1..9 {
            arena.insert_tail(0, x);
        }
        arena.sort(0, &mut |a, b| keys[a] - keys[b]);
        assert_eq!(collect(&arena, 0), vec![5, 8, 2, 4, 7, 1, 3, 6]);
    }

    #[test]
    fn remove_keeps_own_links_like_non_debug_c() {
        let mut arena = NgxQueueArena::new(4);
        arena.insert_tail(0, 1);
        arena.insert_tail(0, 2);
        arena.insert_tail(0, 3);
        arena.remove(2);
        assert_eq!(collect(&arena, 0), vec![1, 3]);
        assert_eq!(arena.link(2), NgxQueueLink { prev: 1, next: 3 });
    }

    #[test]
    fn adding_an_empty_queue_rewrites_its_prev_link() {
        let mut arena = NgxQueueArena::new(3);
        arena.insert_tail(0, 2);
        arena.add(0, 1);
        assert_eq!(collect(&arena, 0), vec![2]);
        assert_eq!(arena.link(1), NgxQueueLink { prev: 2, next: 1 });
        assert!(!arena.queue_empty(1));
    }

    #[test]
    fn middle_of_even_and_odd_queues() {
        let mut arena = NgxQueueArena::new(6);
        assert_eq!(arena.middle(0), 0);
        for x in 1..5 {
            arena.insert_tail(0, x);
        }
        assert_eq!(arena.middle(0), 3);
        arena.insert_tail(0, 5);
        assert_eq!(arena.middle(0), 3);
    }
}
