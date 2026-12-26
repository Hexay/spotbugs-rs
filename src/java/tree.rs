//! The red-black trees that `java.util.HashMap` makes of crowded buckets (`HashMap.TreeNode`).
//!
//! Iteration follows a separate list, `order`, in which the root comes first and a new entry
//! comes after its parent. That is why the shape of the tree matters.

use std::cmp::Ordering;

const NONE: usize = usize::MAX;
const LEFT: usize = 0;
const RIGHT: usize = 1;

#[derive(Clone)]
struct Node {
    hash: i32,
    parent: usize,
    children: [usize; 2],
    is_red: bool,
}

#[derive(Clone)]
pub struct Tree {
    nodes: Vec<Node>,
    root: usize,
    /// The node of each entry of the bucket.
    order: Vec<usize>,
}

impl Tree {
    /// `treeify`. `compare` gets the positions of two entries with the same hash.
    pub fn new(hashes: &[i32], compare: impl Fn(usize, usize) -> Ordering) -> Self {
        let order = (0..hashes.len()).collect();
        let mut tree = Self { nodes: Vec::with_capacity(hashes.len()), root: NONE, order };
        for (position, &hash) in hashes.iter().enumerate() {
            tree.attach(hash, |other| compare(position, other));
        }
        tree
    }

    /// `putTreeVal`: gives the position for the new entry. `compare` compares it with the entry at
    /// a position, which has the same hash.
    pub fn insert(&mut self, hash: i32, compare: impl Fn(usize) -> Ordering) -> usize {
        let mut order = std::mem::take(&mut self.order);
        let parent = self.attach(hash, |other| compare(position_of(other, &order)));
        let position = position_of(parent, &order) + 1;
        order.insert(position, self.nodes.len() - 1);
        self.order = order;
        position
    }

    /// `moveRootToFront`: gives the position where the root was.
    pub fn move_root_to_front(&mut self) -> usize {
        let position = position_of(self.root, &self.order);
        self.order[..=position].rotate_right(1);
        position
    }

    /// Whether `removeTreeNode` turns the tree back into a list instead of removing from it.
    pub fn is_small(&self) -> bool {
        let left = self.child(self.root, LEFT);
        self.child(self.root, RIGHT) == NONE || self.child(left, LEFT) == NONE
    }

    /// `removeTreeNode`
    pub fn remove(&mut self, position: usize) {
        let node = self.order.remove(position);
        let [left, right] = self.nodes[node].children;
        if left != NONE && right != NONE {
            self.swap_with_successor(node);
        }
        let [left, right] = self.nodes[node].children;
        let replacement = [left, right, node].into_iter().find(|&n| n != NONE).unwrap_or(node);
        if replacement != node {
            self.replace_child(self.parent(node), node, replacement);
            if self.root == replacement {
                self.set_red(replacement, false);
            }
        }
        if !self.is_red(node) {
            self.balance_deletion(replacement);
        }
        if replacement == node {
            self.replace_child(self.parent(node), node, NONE);
        }
    }

    /// Adds a leaf and gives its parent. `compare` gets a node.
    fn attach(&mut self, hash: i32, compare: impl Fn(usize) -> Ordering) -> usize {
        let (mut parent, mut side, mut next) = (NONE, LEFT, self.root);
        while next != NONE {
            parent = next;
            // The original decides between incomparable keys by their identity hash codes.
            let order = hash.cmp(&self.nodes[next].hash).then_with(|| compare(next));
            side = if order.is_gt() { RIGHT } else { LEFT };
            next = self.nodes[next].children[side];
        }
        let leaf = self.nodes.len();
        self.nodes.push(Node { hash, parent, children: [NONE; 2], is_red: true });
        if parent != NONE {
            self.nodes[parent].children[side] = leaf;
        }
        self.balance_insertion(leaf);
        parent
    }

    fn swap_with_successor(&mut self, node: usize) {
        let [left, right] = self.nodes[node].children;
        let mut successor = right;
        while self.child(successor, LEFT) != NONE {
            successor = self.child(successor, LEFT);
        }
        let color = self.is_red(successor);
        self.set_red(successor, self.is_red(node));
        self.set_red(node, color);
        let (parent, lower) = (self.parent(node), self.child(successor, RIGHT));
        let successor_parent = self.parent(successor);
        self.replace_child(parent, node, successor);
        if successor == right {
            self.set_child(successor, RIGHT, node);
        } else {
            self.set_child(successor_parent, LEFT, node);
            self.set_child(successor, RIGHT, right);
        }
        self.set_child(successor, LEFT, left);
        self.set_child(node, LEFT, NONE);
        self.set_child(node, RIGHT, lower);
    }

    /// `rotateLeft` or `rotateRight`
    fn rotate(&mut self, node: usize, side: usize) {
        let up = self.child(node, 1 - side);
        if up == NONE {
            return;
        }
        self.set_child(node, 1 - side, self.child(up, side));
        self.replace_child(self.parent(node), node, up);
        if self.root == up {
            self.set_red(up, false);
        }
        self.set_child(up, side, node);
    }

    fn balance_insertion(&mut self, mut node: usize) {
        loop {
            let mut parent = self.parent(node);
            if parent == NONE {
                self.set_red(node, false);
                self.root = node;
                return;
            }
            let mut above = self.parent(parent);
            if !self.is_red(parent) || above == NONE {
                return;
            }
            let side = self.side_of(above, parent);
            let uncle = self.child(above, 1 - side);
            if self.is_red(uncle) {
                self.set_red(uncle, false);
                self.set_red(parent, false);
                self.set_red(above, true);
                node = above;
                continue;
            }
            if node == self.child(parent, 1 - side) {
                node = parent;
                self.rotate(node, side);
                parent = self.parent(node);
                above = self.parent(parent);
            }
            self.set_red(parent, false);
            self.set_red(above, true);
            self.rotate(above, 1 - side);
        }
    }

    fn balance_deletion(&mut self, mut node: usize) {
        while node != self.root {
            if self.is_red(node) {
                self.set_red(node, false);
                return;
            }
            let mut parent = self.parent(node);
            let side = self.side_of(parent, node);
            let mut sibling = self.child(parent, 1 - side);
            if self.is_red(sibling) {
                self.set_red(sibling, false);
                self.set_red(parent, true);
                self.rotate(parent, side);
                parent = self.parent(node);
                sibling = self.child(parent, 1 - side);
            }
            let (near, far) = (self.child(sibling, side), self.child(sibling, 1 - side));
            if !self.is_red(near) && !self.is_red(far) {
                self.set_red(sibling, true);
                node = parent;
                continue;
            }
            if !self.is_red(far) {
                self.set_red(near, false);
                self.set_red(sibling, true);
                self.rotate(sibling, 1 - side);
                parent = self.parent(node);
                sibling = self.child(parent, 1 - side);
            }
            self.set_red(sibling, self.is_red(parent));
            self.set_red(self.child(sibling, 1 - side), false);
            self.set_red(parent, false);
            self.rotate(parent, side);
            return;
        }
    }

    fn parent(&self, node: usize) -> usize {
        self.nodes.get(node).map_or(NONE, |n| n.parent)
    }

    fn child(&self, node: usize, side: usize) -> usize {
        self.nodes.get(node).map_or(NONE, |n| n.children[side])
    }

    fn side_of(&self, parent: usize, child: usize) -> usize {
        usize::from(self.child(parent, LEFT) != child)
    }

    fn is_red(&self, node: usize) -> bool {
        self.nodes.get(node).is_some_and(|n| n.is_red)
    }

    fn set_red(&mut self, node: usize, is_red: bool) {
        if let Some(node) = self.nodes.get_mut(node) {
            node.is_red = is_red;
        }
    }

    fn set_child(&mut self, parent: usize, side: usize, child: usize) {
        self.nodes[parent].children[side] = child;
        if let Some(child) = self.nodes.get_mut(child) {
            child.parent = parent;
        }
    }

    fn replace_child(&mut self, parent: usize, old: usize, new: usize) {
        if parent != NONE {
            self.set_child(parent, self.side_of(parent, old), new);
            return;
        }
        self.root = new;
        if let Some(new) = self.nodes.get_mut(new) {
            new.parent = NONE;
        }
    }
}

fn position_of(node: usize, order: &[usize]) -> usize {
    order.iter().position(|&n| n == node).expect("every node has an entry")
}
