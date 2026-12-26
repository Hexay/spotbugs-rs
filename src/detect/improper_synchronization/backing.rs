//! Which collections are only views of others.

use std::rc::Rc;

use super::reachable::{find, with_access, Reachable};
use crate::analysis::MemberId;
use crate::classfile::instructions::op;
use crate::classfile::MemberRef;
use crate::dataflow::type_of_field;
use crate::detect::context::{ClassContext, Shared};
use crate::detect::method_context::MethodContext;
use crate::java::JavaHashMap;
use crate::types::Type;

/// The backing collections of the collection in each field.
#[derive(Default)]
pub struct Backing(JavaHashMap<Rc<MemberId>, JavaHashMap<Rc<MemberId>, ()>>);

impl Backing {
    pub fn of(&self, field: &Rc<MemberId>) -> impl Iterator<Item = &Rc<MemberId>> {
        self.0.get(field).into_iter().flat_map(JavaHashMap::keys)
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }

    /// `analyzeAssignments`, for all fields or a specific one.
    pub fn note_assignments(&mut self, method: &MethodContext, wanted: Option<&MemberId>) {
        let shared = method.class.shared;
        for store in find(method, &[op::PUTFIELD, op::PUTSTATIC]) {
            let Some(field) = store.field.clone() else { continue };
            if wanted.is_some_and(|wanted| *wanted != *field) {
                continue;
            }
            let backing = stored_collection(&store).filter(|backing| is_collection(shared, backing));
            if let Some(backing) = backing {
                let indirect: Vec<_> = self.of(&backing).cloned().collect();
                let known = self.0.get_or_put_default(field);
                known.insert(backing, ());
                known.extend(indirect.into_iter().map(|field| (field, ())));
            }
        }
    }

    /// `analyzeAssignmentsInHierarchy`
    pub fn note_inherited_assignments(&mut self, class: &ClassContext, lock: &MemberId) {
        let classes = &class.shared.classes;
        let superclasses = classes.problems.check(classes.superclasses(class.class));
        let superclasses = superclasses.unwrap_or_default();
        for superclass in superclasses.iter().filter(|superclass| superclass.name == lock.class) {
            let superclass = ClassContext::new(superclass, class.shared);
            for method in superclass.methods_with_code() {
                if !is_overridden(class, &method) {
                    self.note_assignments(&method, Some(lock));
                }
            }
        }
    }
}

/// Whether the class has a method with the same name and descriptor.
pub fn is_overridden(class: &ClassContext, method: &MethodContext) -> bool {
    let method = method.method;
    class.class.methods.iter().any(|own| {
        own.name == method.name && own.descriptor == method.descriptor
    })
}

pub fn is_collection(shared: &Shared, field: &MemberId) -> bool {
    let kind = type_of_field(&with_access(shared, field), shared.knowledge());
    let is_a = |name| shared.classes.is_subtype_of(&kind, &Type::of_class(name));
    // A missing supertype that hides the first answer prevents the second question.
    let is_container =
        || is_a("java.util.Collection").and_then(|is| Ok(is || is_a("java.util.Map")?));
    kind.is_reference() && is_container().unwrap_or(false)
}

/// The field with the collection that the stored one depends on.
fn stored_collection(store: &Reachable) -> Option<Rc<MemberId>> {
    let top = store.top.as_ref()?;
    let before_call = |offset: usize| store.before_call.get(offset).cloned().flatten();
    if let Some(method) = top.returned_by() {
        let offset = wrapped_argument(method).filter(|_| !top.is_newly_allocated())?;
        before_call(offset)
    } else if let Some(field) = top.field() {
        Some(Rc::new(field.clone()))
    } else if IMMUTABLE.contains(&&*top.signature) {
        before_call(0)
    } else {
        None
    }
}

const IMMUTABLE: [&str; 8] = [
    "Ljava/util/Arrays$ArrayList;",
    "Ljava/util/Collections$UnmodifiableList;",
    "Ljava/util/Collections$UnmodifiableMap;",
    "Ljava/util/Collections$UnmodifiableSortedMap;",
    "Ljava/util/Collections$UnmodifiableSet;",
    "Ljava/util/Collections$UnmodifiableNavigableMap;",
    "Ljava/util/Collections$UnmodifiableSortedSet;",
    "Ljava/util/Collections$UnmodifiableNavigableSet;",
];

/// `WRAPPER_IMPLEMENTATIONS`: where the wrapped collection is on the stack.
fn wrapped_argument(method: &MemberId) -> Option<usize> {
    let MemberRef { class, name, descriptor } = method.as_ref();
    match (class, name, descriptor, method.is_static) {
        ("java/util/Map", "keySet" | "entrySet", "()Ljava/util/Set;", false)
        | ("java/util/Map", "values", "()Ljava/util/Collection;", false) => Some(0),
        ("java/util/List", "subList", "(II)Ljava/util/List;", false) => Some(2),
        ("java/util/Collections", _, _, true) => {
            let (kind, offset) = if let Some(kind) = name.strip_prefix("synchronized") {
                (kind, 0)
            } else if let Some(kind) = name.strip_prefix("checked") {
                (kind, if kind.ends_with("Map") { 2 } else { 1 })
            } else {
                (name.strip_prefix("unmodifiable").filter(|kind| *kind == "Collection")?, 0)
            };
            let is_known = match kind {
                "Collection" | "List" | "Set" | "SortedSet" | "NavigableSet" | "Map"
                | "SortedMap" | "NavigableMap" => true,
                "Queue" => offset > 0,
                _ => false,
            };
            let element_types = "Ljava/lang/Class;".repeat(offset);
            let expected = format!("(Ljava/util/{kind};{element_types})Ljava/util/{kind};");
            (is_known && descriptor == expected).then_some(offset)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_wrappers() {
        let offset = |name, descriptor| {
            let method = MemberRef { class: "java/util/Collections", name, descriptor };
            wrapped_argument(&MemberId::declared(method, true))
        };
        assert_eq!(offset("synchronizedMap", "(Ljava/util/Map;)Ljava/util/Map;"), Some(0));
        let checked = "(Ljava/util/Map;Ljava/lang/Class;Ljava/lang/Class;)Ljava/util/Map;";
        assert_eq!(offset("checkedMap", checked), Some(2));
        assert_eq!(offset("unmodifiableList", "(Ljava/util/List;)Ljava/util/List;"), None);
    }
}
