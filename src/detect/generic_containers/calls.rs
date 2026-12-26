//! The methods of containers that take an element without checking its type.

use crate::classfile::MemberRef;

const COLLECTION: &str = "java/util/Collection";
const DEQUE: &str = "java/util/Deque";
const LIST: &str = "java/util/List";
const VECTOR: &str = "java/util/Vector";
const MAP: &str = "java/util/Map";
const CONCURRENT_MAP: &str = "java/util/concurrent/ConcurrentMap";
const MULTIMAP: &str = "com/google/common/collect/Multimap";
const MULTISET: &str = "com/google/common/collect/Multiset";
const TABLE: &str = "com/google/common/collect/Table";
const SETS: &str = "com/google/common/collect/Sets";
const ITERABLES: &str = "com/google/common/collect/Iterables";
const ITERATORS: &str = "com/google/common/collect/Iterators";

const ONE: &str = "(Ljava/lang/Object;)";
const TWO: &str = "(Ljava/lang/Object;Ljava/lang/Object;)";
const WITH_INDEX: &str = "(Ljava/lang/Object;I)";
const ALL: &str = "(Ljava/util/Collection;)";
const SET_PAIR: &str = "(Ljava/util/Set;Ljava/util/Set;)";
const IN_ITERABLE: &str = "(Ljava/lang/Iterable;Ljava/lang/Object;)";
const ALL_IN_ITERABLE: &str = "(Ljava/lang/Iterable;Ljava/util/Collection;)";
const ITERABLE_PAIR: &str = "(Ljava/lang/Iterable;Ljava/lang/Iterable;)";
const IN_ITERATOR: &str = "(Ljava/util/Iterator;Ljava/lang/Object;)";
const ALL_IN_ITERATOR: &str = "(Ljava/util/Iterator;Ljava/util/Collection;)";
const ITERATOR_PAIR: &str = "(Ljava/util/Iterator;Ljava/util/Iterator;)";

/// Class, name, arguments, the argument to check and the type parameter that it should have.
/// Without a parameter, the argument is a container of the same elements.
type Row = (&'static str, &'static str, &'static str, usize, Option<usize>);

const CHECKED: &[Row] = &[
    (COLLECTION, "contains", ONE, 0, Some(0)),
    (COLLECTION, "remove", ONE, 0, Some(0)),
    (COLLECTION, "containsAll", ALL, 0, None),
    (COLLECTION, "removeAll", ALL, 0, None),
    (COLLECTION, "retainAll", ALL, 0, None),
    (DEQUE, "removeFirstOccurrence", ONE, 0, Some(0)),
    (DEQUE, "removeLastOccurrence", ONE, 0, Some(0)),
    (LIST, "indexOf", ONE, 0, Some(0)),
    (LIST, "lastIndexOf", ONE, 0, Some(0)),
    (VECTOR, "indexOf", WITH_INDEX, 0, Some(0)),
    (VECTOR, "lastIndexOf", WITH_INDEX, 0, Some(0)),
    (MAP, "containsKey", ONE, 0, Some(0)),
    (MAP, "containsValue", ONE, 0, Some(1)),
    (MAP, "get", ONE, 0, Some(0)),
    (MAP, "remove", ONE, 0, Some(0)),
    ("java/util/Hashtable", "contains", ONE, 0, Some(1)),
    ("java/util/concurrent/ConcurrentHashMap", "contains", ONE, 0, Some(1)),
    (CONCURRENT_MAP, "remove", TWO, 0, Some(0)),
    (CONCURRENT_MAP, "remove", TWO, 1, Some(1)),
    (MULTIMAP, "containsEntry", TWO, 0, Some(0)),
    (MULTIMAP, "containsEntry", TWO, 1, Some(1)),
    (MULTIMAP, "containsKey", ONE, 0, Some(0)),
    (MULTIMAP, "containsValue", ONE, 0, Some(1)),
    (MULTIMAP, "remove", TWO, 0, Some(0)),
    (MULTIMAP, "remove", TWO, 1, Some(1)),
    (MULTIMAP, "removeAll", ONE, 0, Some(0)),
    ("com/google/common/cache/Cache", "invalidate", ONE, 0, Some(0)),
    (MULTISET, "count", ONE, 0, Some(0)),
    (MULTISET, "remove", WITH_INDEX, 0, Some(0)),
    (TABLE, "contains", TWO, 0, Some(0)),
    (TABLE, "contains", TWO, 1, Some(1)),
    (TABLE, "containsRow", ONE, 0, Some(0)),
    (TABLE, "containsColumn", ONE, 0, Some(1)),
    (TABLE, "containsValue", ONE, 0, Some(2)),
    (TABLE, "get", TWO, 0, Some(0)),
    (TABLE, "get", TWO, 1, Some(1)),
    (TABLE, "remove", TWO, 0, Some(0)),
    (TABLE, "remove", TWO, 1, Some(1)),
    (SETS, "intersection", SET_PAIR, 1, None),
    (SETS, "difference", SET_PAIR, 1, None),
    (SETS, "symmetricDifference", SET_PAIR, 1, None),
    (ITERABLES, "contains", IN_ITERABLE, 1, Some(0)),
    (ITERABLES, "removeAll", ALL_IN_ITERABLE, 1, None),
    (ITERABLES, "retainAll", ALL_IN_ITERABLE, 1, None),
    (ITERABLES, "elementsEqual", ITERABLE_PAIR, 1, None),
    (ITERABLES, "frequency", IN_ITERABLE, 1, Some(0)),
    (ITERATORS, "contains", IN_ITERATOR, 1, Some(0)),
    (ITERATORS, "removeAll", ALL_IN_ITERATOR, 1, None),
    (ITERATORS, "retainAll", ALL_IN_ITERATOR, 1, None),
    (ITERATORS, "elementsEqual", ITERATOR_PAIR, 1, None),
    (ITERATORS, "frequency", IN_ITERATOR, 1, Some(0)),
];

#[derive(Debug, Clone, Copy)]
pub struct Check {
    /// Slashed
    pub container: &'static str,
    pub argument: usize,
    pub parameter: Option<usize>,
}

/// What to check for a call, if the called method belongs to the container.
pub fn checks_of(called: MemberRef) -> impl Iterator<Item = Check> {
    let arguments = called.descriptor.split_inclusive(')').next().unwrap_or_default().to_owned();
    let name = called.name.to_owned();
    let is_match = move |row: &&Row| row.1 == name && row.2 == arguments;
    CHECKED.iter().filter(is_match).map(|&(container, _, _, argument, parameter)| Check {
        container,
        argument,
        parameter,
    })
}

impl Check {
    /// How many type parameters the container has.
    pub fn parameter_count(&self) -> usize {
        let name = self.container.rsplit('/').next().unwrap_or_default();
        match name {
            "Table" => 3,
            "Hashtable" => 2,
            _ if name.to_lowercase().ends_with("map") => 2,
            _ => 1,
        }
    }
}
