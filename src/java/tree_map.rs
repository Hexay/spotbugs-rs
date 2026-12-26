//! `java.util.TreeMap`, for comparators that are not transitive: what they find depends on the
//! shape of the red-black tree.

use std::cmp::Ordering;

const LEFT: usize = 0;
const RIGHT: usize = 1;

struct Node<K, V> {
    key: K,
    value: V,
    parent: Option<usize>,
    children: [Option<usize>; 2],
    is_red: bool,
}

/// The comparator is given with each call.
pub struct TreeMap<K, V> {
    /// Also has the removed ones.
    nodes: Vec<Node<K, V>>,
    root: Option<usize>,
}

impl<K, V> Default for TreeMap<K, V> {
    fn default() -> Self {
        Self { nodes: Vec::new(), root: None }
    }
}

impl<K: Copy, V: Default> TreeMap<K, V> {
    /// `compare` is for the wanted key and one of the map.
    pub fn get_mut(&mut self, compare: impl Fn(K) -> Ordering) -> Option<&mut V> {
        let node = self.find(compare).ok()?;
        Some(&mut self.nodes[node].value)
    }

    pub fn get_or_insert_default(&mut self, key: K, compare: impl Fn(K) -> Ordering) -> &mut V {
        let node = self.find(compare).unwrap_or_else(|place| self.insert(key, place));
        &mut self.nodes[node].value
    }

    pub fn remove(&mut self, compare: impl Fn(K) -> Ordering) {
        if let Ok(node) = self.find(compare) {
            self.delete(node);
        }
    }

    /// The node, or else the parent and the side for a new one.
    fn find(&self, compare: impl Fn(K) -> Ordering) -> Result<usize, Option<(usize, usize)>> {
        let mut place = None;
        let mut next = self.root;
        while let Some(node) = next {
            let side = match compare(self.nodes[node].key) {
                Ordering::Less => LEFT,
                Ordering::Equal => return Ok(node),
                Ordering::Greater => RIGHT,
            };
            place = Some((node, side));
            next = self.nodes[node].children[side];
        }
        Err(place)
    }

    fn insert(&mut self, key: K, place: Option<(usize, usize)>) -> usize {
        let node = self.nodes.len();
        let parent = place.map(|(parent, _)| parent);
        self.nodes.push(Node { key, value: V::default(), parent, children: [None; 2], is_red: true });
        match place {
            Some((parent, side)) => self.nodes[parent].children[side] = Some(node),
            None => self.root = Some(node),
        }
        self.fix_after_insertion(node);
        node
    }

    fn is_red(&self, node: Option<usize>) -> bool {
        node.is_some_and(|node| self.nodes[node].is_red)
    }

    fn paint(&mut self, node: Option<usize>, is_red: bool) {
        if let Some(node) = node {
            self.nodes[node].is_red = is_red;
        }
    }

    fn side_of(&self, node: usize, parent: usize) -> usize {
        if self.nodes[parent].children[LEFT] == Some(node) { LEFT } else { RIGHT }
    }

    /// Puts `new` where `old` is below its parent.
    fn replace(&mut self, old: usize, new: Option<usize>) {
        let parent = self.nodes[old].parent;
        match parent {
            Some(parent) => {
                let side = self.side_of(old, parent);
                self.nodes[parent].children[side] = new;
            }
            None => self.root = new,
        }
        if let Some(new) = new {
            self.nodes[new].parent = parent;
        }
    }

    /// Moves the node down to `side`.
    fn rotate(&mut self, node: usize, side: usize) {
        let Some(child) = self.nodes[node].children[1 - side] else { return };
        let inner = self.nodes[child].children[side];
        self.nodes[node].children[1 - side] = inner;
        if let Some(inner) = inner {
            self.nodes[inner].parent = Some(node);
        }
        self.replace(node, Some(child));
        self.nodes[child].children[side] = Some(node);
        self.nodes[node].parent = Some(child);
    }

    fn fix_after_insertion(&mut self, mut node: usize) {
        while let Some(mut parent) = self.nodes[node].parent.filter(|&p| self.nodes[p].is_red) {
            let Some(grandparent) = self.nodes[parent].parent else { break };
            let side = self.side_of(parent, grandparent);
            let uncle = self.nodes[grandparent].children[1 - side];
            if self.is_red(uncle) {
                self.nodes[parent].is_red = false;
                self.paint(uncle, false);
                self.nodes[grandparent].is_red = true;
                node = grandparent;
                continue;
            }
            if self.side_of(node, parent) != side {
                self.rotate(parent, side);
                std::mem::swap(&mut node, &mut parent);
            }
            self.nodes[parent].is_red = false;
            self.nodes[grandparent].is_red = true;
            self.rotate(grandparent, 1 - side);
        }
        self.paint(self.root, false);
    }

    fn delete(&mut self, mut node: usize) {
        if let [Some(_), Some(mut next)] = self.nodes[node].children {
            while let Some(left) = self.nodes[next].children[LEFT] {
                next = left;
            }
            self.nodes[node].key = self.nodes[next].key;
            self.nodes[node].value = std::mem::take(&mut self.nodes[next].value);
            node = next;
        }
        let [left, right] = self.nodes[node].children;
        let is_black = !self.nodes[node].is_red;
        if let Some(child) = left.or(right) {
            self.replace(node, Some(child));
            if is_black {
                self.fix_after_deletion(child);
            }
        } else {
            if is_black {
                self.fix_after_deletion(node);
            }
            self.replace(node, None);
        }
    }

    fn fix_after_deletion(&mut self, mut node: usize) {
        while let Some(parent) = self.nodes[node].parent.filter(|_| !self.nodes[node].is_red) {
            let side = self.side_of(node, parent);
            let other = 1 - side;
            let mut sibling = self.nodes[parent].children[other];
            if self.is_red(sibling) {
                self.paint(sibling, false);
                self.nodes[parent].is_red = true;
                self.rotate(parent, side);
                sibling = self.nodes[parent].children[other];
            }
            let nephew = |map: &Self, side: usize| sibling.and_then(|s| map.nodes[s].children[side]);
            if !self.is_red(nephew(self, LEFT)) && !self.is_red(nephew(self, RIGHT)) {
                self.paint(sibling, true);
                node = parent;
                continue;
            }
            if !self.is_red(nephew(self, other)) {
                self.paint(nephew(self, side), false);
                self.paint(sibling, true);
                if let Some(sibling) = sibling {
                    self.rotate(sibling, other);
                }
                sibling = self.nodes[parent].children[other];
            }
            self.paint(sibling, self.nodes[parent].is_red);
            self.nodes[parent].is_red = false;
            self.paint(sibling.and_then(|s| self.nodes[s].children[other]), false);
            self.rotate(parent, side);
            break;
        }
        self.nodes[node].is_red = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Checks the colors, the links and the order. Returns the number of black nodes on a path.
    fn check(map: &TreeMap<i32, i32>, node: Option<usize>, parent: Option<usize>, keys: &mut Vec<i32>) -> usize {
        let Some(index) = node else { return 1 };
        let node = &map.nodes[index];
        assert_eq!(node.parent, parent);
        assert!(!(node.is_red && node.children.iter().any(|&child| map.is_red(child))));
        let left = check(map, node.children[LEFT], Some(index), keys);
        keys.push(node.key);
        assert_eq!(left, check(map, node.children[RIGHT], Some(index), keys));
        left + usize::from(!node.is_red)
    }

    #[test]
    fn stays_a_red_black_tree() {
        let mut map = TreeMap::<i32, i32>::default();
        let mut expected: Vec<i32> = (0..200).map(|i| i * 73 % 211).collect();
        for &key in &expected {
            *map.get_or_insert_default(key, |other| key.cmp(&other)) = key;
        }
        expected.sort();
        for removed in (0..211).map(|i| i * 37 % 211) {
            map.remove(|other| removed.cmp(&other));
            expected.retain(|&key| key != removed);
            let mut keys = Vec::new();
            check(&map, map.root, None, &mut keys);
            assert_eq!(keys, expected);
            assert!(!map.is_red(map.root));
        }
        assert!(map.root.is_none());
    }
}
