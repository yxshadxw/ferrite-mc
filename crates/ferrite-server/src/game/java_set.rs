//! `java.util.HashSet<BlockPos>` down to its iteration order, which several features turn into
//! blocks: a crowded bucket becomes a red-black tree, and that reorders its entries.

/// No node.
const NIL: u32 = u32::MAX;

/// `TREEIFY_THRESHOLD`, `UNTREEIFY_THRESHOLD` and `MIN_TREEIFY_CAPACITY` of `HashMap`.
const TREEIFY: usize = 8;
const UNTREEIFY: usize = 6;
const MIN_TREEIFY_CAPACITY: usize = 64;

struct Node {
    pos: [i32; 3],
    /// `HashMap.hash`, compared signed.
    hash: i32,
    next: u32,
    prev: u32,
    parent: u32,
    left: u32,
    right: u32,
    red: bool,
    tree: bool,
}

/// A Java `HashSet<BlockPos>`.
#[derive(Default)]
pub(super) struct JavaPosSet {
    /// First node of every bucket; the length is a power of two.
    table: Vec<u32>,
    nodes: Vec<Node>,
    len: usize,
    /// No bucket before this one has a node.
    first: usize,
}

/// `HashMap.hash` of a `BlockPos`.
fn hash_of([x, y, z]: [i32; 3]) -> i32 {
    let hash = z
        .wrapping_mul(31)
        .wrapping_add(y)
        .wrapping_mul(31)
        .wrapping_add(x) as u32;
    (hash ^ (hash >> 16)) as i32
}

/// The positions in the iteration order of a Java `HashSet<BlockPos>` they were added to.
pub(super) fn java_set_order(positions: &[[i32; 3]]) -> Vec<[i32; 3]> {
    let mut set = JavaPosSet::default();
    set.clear();
    set.nodes.reserve(positions.len());
    for &pos in positions {
        set.insert(pos);
    }
    set.positions()
}

/// Chunks in the iteration order of the fastutil `LongOpenHashSet` they were added to: the order
/// in which a chunk visits the structure starts that reach it.
pub(super) fn long_set_order(chunks: &[(i32, i32)]) -> Vec<(i32, i32)> {
    // `arraySize(expected, 0.75)`; the set starts out for 16 entries and doubles when full.
    let mut size = 32;
    while chunks.len() > size * 3 / 4 {
        size *= 2;
    }
    let pack = |&(x, z): &(i32, i32)| u64::from(x as u32) | u64::from(z as u32) << 32;
    let mut table = vec![None; size];
    for chunk in chunks.iter().filter(|chunk| pack(chunk) != 0) {
        // `HashCommon.mix(long)`.
        let mut hash = pack(chunk).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        hash ^= hash >> 32;
        hash ^= hash >> 16;
        let mut at = hash as usize & (size - 1);
        while table[at].is_some_and(|other| other != *chunk) {
            at = (at + 1) & (size - 1);
        }
        table[at] = Some(*chunk);
    }
    // The key 0 lives outside the table and comes first, the table is read backwards.
    let zero = chunks.iter().find(|chunk| pack(chunk) == 0).copied();
    zero.into_iter()
        .chain(table.into_iter().rev().flatten())
        .collect()
}

impl JavaPosSet {
    pub(super) fn clear(&mut self) {
        self.table.clear();
        self.table.resize(16, NIL);
        self.nodes.clear();
        self.len = 0;
        self.first = 0;
    }

    fn positions(&self) -> Vec<[i32; 3]> {
        let mut out = Vec::with_capacity(self.len);
        for &head in &self.table {
            let mut at = head;
            while at != NIL {
                out.push(self.node(at).pos);
                at = self.node(at).next;
            }
        }
        out
    }

    fn node(&self, at: u32) -> &Node {
        &self.nodes[at as usize]
    }

    fn edit(&mut self, at: u32) -> &mut Node {
        &mut self.nodes[at as usize]
    }

    fn bucket(&self, at: u32) -> usize {
        self.node(at).hash as usize & (self.table.len() - 1)
    }

    fn red(&self, at: u32) -> bool {
        at != NIL && self.node(at).red
    }

    /// `HashMap.putVal`.
    pub(super) fn insert(&mut self, pos: [i32; 3]) {
        let hash = hash_of(pos);
        let bucket = hash as usize & (self.table.len() - 1);
        let mut last = NIL;
        let mut count = 0;
        let mut at = self.table[bucket];
        while at != NIL {
            if self.node(at).pos == pos {
                return;
            }
            last = at;
            count += 1;
            at = self.node(at).next;
        }
        let new = self.nodes.len() as u32;
        self.nodes.push(Node {
            pos,
            hash,
            next: NIL,
            prev: NIL,
            parent: NIL,
            left: NIL,
            right: NIL,
            red: false,
            tree: false,
        });
        self.first = self.first.min(bucket);
        if last == NIL {
            self.table[bucket] = new;
        } else if self.node(last).tree {
            self.put_tree_node(bucket, new);
        } else {
            self.edit(last).next = new;
            if count >= TREEIFY {
                if self.table.len() < MIN_TREEIFY_CAPACITY {
                    self.resize();
                } else {
                    self.treeify_bucket(bucket);
                }
            }
        }
        self.len += 1;
        if self.len * 4 > self.table.len() * 3 {
            self.resize();
        }
    }

    /// `iterator().next()` followed by `remove()`.
    pub(super) fn pop_first(&mut self) -> Option<[i32; 3]> {
        if self.len == 0 {
            return None;
        }
        while self.table[self.first] == NIL {
            self.first += 1;
        }
        let at = self.table[self.first];
        if self.node(at).tree {
            self.remove_first_tree_node(self.first);
        } else {
            self.table[self.first] = self.node(at).next;
        }
        self.len -= 1;
        Some(self.node(at).pos)
    }

    /// `HashMap.resize` and `TreeNode.split`.
    fn resize(&mut self) {
        let old = std::mem::take(&mut self.table);
        self.table = vec![NIL; old.len() * 2];
        self.first = usize::MAX;
        for (bucket, &head) in old.iter().enumerate() {
            if head == NIL {
                continue;
            }
            self.first = self.first.min(bucket);
            let tree = self.node(head).tree;
            let mut heads = [NIL; 2];
            let mut tails = [NIL; 2];
            let mut counts = [0; 2];
            let mut at = head;
            while at != NIL {
                let next = self.node(at).next;
                let half = usize::from(self.node(at).hash as usize & old.len() != 0);
                self.edit(at).next = NIL;
                self.edit(at).prev = tails[half];
                if tails[half] == NIL {
                    heads[half] = at;
                } else {
                    self.edit(tails[half]).next = at;
                }
                tails[half] = at;
                counts[half] += 1;
                at = next;
            }
            for half in 0..2 {
                let index = bucket + half * old.len();
                self.table[index] = heads[half];
                if !tree || heads[half] == NIL {
                    continue;
                }
                if counts[half] <= UNTREEIFY {
                    let mut at = heads[half];
                    while at != NIL {
                        self.edit(at).tree = false;
                        at = self.node(at).next;
                    }
                } else if heads[1 - half] != NIL {
                    self.treeify(index);
                }
            }
        }
        // Buckets of the upper half can come first only when the lower half is empty.
        self.first = self.first.min(self.table.len() - 1);
    }

    /// `HashMap.treeifyBin`.
    fn treeify_bucket(&mut self, bucket: usize) {
        let mut prev = NIL;
        let mut at = self.table[bucket];
        while at != NIL {
            let node = self.edit(at);
            node.tree = true;
            node.prev = prev;
            prev = at;
            at = node.next;
        }
        self.treeify(bucket);
    }

    /// `TreeNode.treeify`.
    fn treeify(&mut self, bucket: usize) {
        let mut root = NIL;
        let mut at = self.table[bucket];
        while at != NIL {
            let node = self.edit(at);
            (node.left, node.right) = (NIL, NIL);
            let next = node.next;
            if root == NIL {
                (node.parent, node.red) = (NIL, false);
                root = at;
            } else {
                self.attach(root, at);
                root = self.balance_insertion(root, at);
            }
            at = next;
        }
        self.move_root_to_front(root);
    }

    /// Hangs a node below the leaf its hash belongs to, and gives that leaf back.
    fn attach(&mut self, root: u32, new: u32) -> u32 {
        let hash = self.node(new).hash;
        let mut at = root;
        loop {
            // Equal hashes are ordered by identity in Java; positions this close never share one.
            let left = hash <= self.node(at).hash;
            let child = if left {
                self.node(at).left
            } else {
                self.node(at).right
            };
            if child != NIL {
                at = child;
                continue;
            }
            self.edit(new).parent = at;
            if left {
                self.edit(at).left = new;
            } else {
                self.edit(at).right = new;
            }
            return at;
        }
    }

    fn root(&self, mut at: u32) -> u32 {
        while self.node(at).parent != NIL {
            at = self.node(at).parent;
        }
        at
    }

    /// `TreeNode.putTreeVal`: the new node follows its parent in the list.
    fn put_tree_node(&mut self, bucket: usize, new: u32) {
        let root = self.root(self.table[bucket]);
        self.edit(new).tree = true;
        let parent = self.attach(root, new);
        let next = std::mem::replace(&mut self.edit(parent).next, new);
        let node = self.edit(new);
        (node.next, node.prev) = (next, parent);
        if next != NIL {
            self.edit(next).prev = new;
        }
        let root = self.balance_insertion(root, new);
        self.move_root_to_front(root);
    }

    /// `TreeNode.moveRootToFront`.
    fn move_root_to_front(&mut self, root: u32) {
        let bucket = self.bucket(root);
        let first = self.table[bucket];
        if first == root {
            return;
        }
        self.table[bucket] = root;
        let (prev, next) = (self.node(root).prev, self.node(root).next);
        if next != NIL {
            self.edit(next).prev = prev;
        }
        if prev != NIL {
            self.edit(prev).next = next;
        }
        if first != NIL {
            self.edit(first).prev = root;
        }
        let node = self.edit(root);
        (node.next, node.prev) = (first, NIL);
    }

    /// `rotateLeft`, or `rotateRight` when `left` is false: the child on the other side takes the
    /// place of `at`.
    fn rotate(&mut self, root: u32, at: u32, left: bool) -> u32 {
        if at == NIL {
            return root;
        }
        let up = self.child(at, !left);
        if up == NIL {
            return root;
        }
        let inner = self.child(up, left);
        self.set_child(at, !left, inner);
        if inner != NIL {
            self.edit(inner).parent = at;
        }
        let parent = self.node(at).parent;
        self.edit(up).parent = parent;
        let mut root = root;
        if parent == NIL {
            root = up;
            self.edit(up).red = false;
        } else {
            let side = self.node(parent).left == at;
            self.set_child(parent, side, up);
        }
        self.set_child(up, left, at);
        self.edit(at).parent = up;
        root
    }

    fn child(&self, at: u32, left: bool) -> u32 {
        if left {
            self.node(at).left
        } else {
            self.node(at).right
        }
    }

    fn set_child(&mut self, at: u32, left: bool, child: u32) {
        if left {
            self.edit(at).left = child;
        } else {
            self.edit(at).right = child;
        }
    }

    fn parent(&self, at: u32) -> u32 {
        if at == NIL { NIL } else { self.node(at).parent }
    }

    /// `TreeNode.balanceInsertion`.
    fn balance_insertion(&mut self, mut root: u32, mut x: u32) -> u32 {
        self.edit(x).red = true;
        loop {
            let mut parent = self.node(x).parent;
            if parent == NIL {
                self.edit(x).red = false;
                return x;
            }
            let mut grand = self.node(parent).parent;
            if !self.node(parent).red || grand == NIL {
                return root;
            }
            let left = self.node(grand).left == parent;
            let uncle = self.child(grand, !left);
            if self.red(uncle) {
                self.edit(uncle).red = false;
                self.edit(parent).red = false;
                self.edit(grand).red = true;
                x = grand;
                continue;
            }
            if x == self.child(parent, !left) {
                x = parent;
                root = self.rotate(root, x, left);
                parent = self.node(x).parent;
                grand = self.parent(parent);
            }
            if parent != NIL {
                self.edit(parent).red = false;
                if grand != NIL {
                    self.edit(grand).red = true;
                    root = self.rotate(root, grand, !left);
                }
            }
        }
    }

    /// `TreeNode.removeTreeNode` of the first node of a bucket, as an iterator does it.
    fn remove_first_tree_node(&mut self, bucket: usize) {
        let p = self.table[bucket];
        let next = self.node(p).next;
        self.table[bucket] = next;
        if next == NIL {
            return;
        }
        self.edit(next).prev = NIL;
        let mut root = self.root(p);
        let (left, right) = (self.node(p).left, self.node(p).right);
        let replacement = if left != NIL && right != NIL {
            // Swaps places with the successor.
            let mut s = right;
            while self.node(s).left != NIL {
                s = self.node(s).left;
            }
            let red = self.node(s).red;
            self.edit(s).red = self.node(p).red;
            self.edit(p).red = red;
            let below = self.node(s).right;
            let above = self.node(p).parent;
            if s == right {
                self.edit(p).parent = s;
                self.edit(s).right = p;
            } else {
                let parent = self.node(s).parent;
                self.edit(p).parent = parent;
                if parent != NIL {
                    let side = self.node(parent).left == s;
                    self.set_child(parent, side, p);
                }
                self.edit(s).right = right;
                self.edit(right).parent = s;
            }
            let node = self.edit(p);
            (node.left, node.right) = (NIL, below);
            if below != NIL {
                self.edit(below).parent = p;
            }
            self.edit(s).left = left;
            self.edit(left).parent = s;
            self.edit(s).parent = above;
            if above == NIL {
                root = s;
            } else {
                let side = self.node(above).left == p;
                self.set_child(above, side, s);
            }
            if below != NIL { below } else { p }
        } else if left != NIL {
            left
        } else if right != NIL {
            right
        } else {
            p
        };
        if replacement != p {
            let above = self.node(p).parent;
            self.edit(replacement).parent = above;
            if above == NIL {
                root = replacement;
                self.edit(replacement).red = false;
            } else {
                let side = self.node(above).left == p;
                self.set_child(above, side, replacement);
            }
            let node = self.edit(p);
            (node.left, node.right, node.parent) = (NIL, NIL, NIL);
        }
        if !self.node(p).red {
            self.balance_deletion(root, replacement);
        }
        if replacement == p {
            let above = std::mem::replace(&mut self.edit(p).parent, NIL);
            if above != NIL {
                if self.node(above).left == p {
                    self.edit(above).left = NIL;
                } else if self.node(above).right == p {
                    self.edit(above).right = NIL;
                }
            }
        }
    }

    /// `TreeNode.balanceDeletion`.
    fn balance_deletion(&mut self, mut root: u32, mut x: u32) {
        loop {
            if x == NIL || x == root {
                return;
            }
            let mut parent = self.node(x).parent;
            if parent == NIL || self.node(x).red {
                self.edit(x).red = false;
                return;
            }
            let left = self.node(parent).left == x;
            let mut sibling = self.child(parent, !left);
            if self.red(sibling) {
                self.edit(sibling).red = false;
                self.edit(parent).red = true;
                root = self.rotate(root, parent, left);
                parent = self.node(x).parent;
                sibling = if parent == NIL {
                    NIL
                } else {
                    self.child(parent, !left)
                };
            }
            if sibling == NIL {
                x = parent;
                continue;
            }
            let (near, far) = (self.child(sibling, left), self.child(sibling, !left));
            if !self.red(near) && !self.red(far) {
                self.edit(sibling).red = true;
                x = parent;
                continue;
            }
            if !self.red(far) {
                if near != NIL {
                    self.edit(near).red = false;
                }
                self.edit(sibling).red = true;
                root = self.rotate(root, sibling, !left);
                parent = self.node(x).parent;
                sibling = if parent == NIL {
                    NIL
                } else {
                    self.child(parent, !left)
                };
            }
            if sibling != NIL {
                self.edit(sibling).red = self.red(parent);
                let far = self.child(sibling, !left);
                if far != NIL {
                    self.edit(far).red = false;
                }
            }
            if parent != NIL {
                self.edit(parent).red = false;
                root = self.rotate(root, parent, left);
            }
            x = root;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{JavaPosSet, java_set_order};

    const ITERATED: [u64; 7] = [
        3995339860354030007,
        5158144645982048139,
        16326530174504920599,
        8960026364831815150,
        11425332850928154593,
        905675960929626368,
        3134861972559188864,
    ];
    const EMPTIED: [u64; 7] = [
        2164067954374324725,
        5125370509962768933,
        1729195843661594183,
        13657618407420591998,
        4845293668862767823,
        6643593987484260864,
        7060065978253141376,
    ];

    fn digest(digest: &mut u64, [x, y, z]: [i32; 3]) {
        for v in [x, y, z] {
            *digest = digest.wrapping_mul(31).wrapping_add(v as i64 as u64);
        }
    }

    /// Discs, boxes and lines of positions, crowded enough to turn buckets into trees.
    fn shapes() -> Vec<Vec<[i32; 3]>> {
        let mut shapes = Vec::new();
        for (origin, r, h) in [
            ([-22764, -25, -21572], 8, 1),
            ([-22805, 19, -21646], 7, 2),
            ([100, 70, 200], 5, 6),
            ([-3, -60, 7], 3, 20),
            ([1000, 64, -1000], 12, 3),
        ] {
            let mut shape = Vec::new();
            for dx in -r..=r {
                for dz in -r..=r {
                    for dy in 0..h {
                        shape.push([origin[0] + dx, origin[1] + dy, origin[2] + dz]);
                    }
                }
            }
            shapes.push(shape);
        }
        // A diagonal has one bucket for a long time.
        shapes.push((0..200).map(|i| [i, 64, -i]).collect());
        shapes.push((0..300).map(|i| [i % 7 * 64, 64, i / 7 * 64]).collect());
        shapes
    }

    /// The numbers come from `java.util.HashSet` itself.
    #[test]
    fn iteration_order_is_that_of_java() {
        let digests: Vec<u64> = shapes()
            .iter()
            .map(|shape| {
                let mut d = 0;
                for pos in java_set_order(shape) {
                    digest(&mut d, pos);
                }
                d
            })
            .collect();
        assert_eq!(digests, ITERATED);
    }

    /// Emptying a set through its iterator while positions are still added to it.
    #[test]
    fn removal_through_the_iterator_is_that_of_java() {
        let digests: Vec<u64> = shapes()
            .iter()
            .map(|shape| {
                let mut set = JavaPosSet::default();
                set.clear();
                let mut d = 0;
                let (first, rest) = shape.split_at(shape.len() / 2);
                first.iter().for_each(|&pos| set.insert(pos));
                let mut rest = rest.iter();
                while let Some(pos) = set.pop_first() {
                    digest(&mut d, pos);
                    for &pos in rest.by_ref().take(2) {
                        set.insert(pos);
                    }
                }
                d
            })
            .collect();
        assert_eq!(digests, EMPTIED);
    }
}
