//! Sets of exceptions, as in `ExceptionSet` and `ExceptionObjectType`.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fmt;
use std::rc::Rc;

use super::{Type, THROWABLE};

/// The exception types seen in a method, in the order in which they were first seen. Sets of
/// exceptions iterate in that order.
#[derive(Debug, Default)]
pub struct ExceptionTypes(RefCell<Vec<Type>>);

#[derive(Debug, Clone)]
pub struct ExceptionSet {
    types: Rc<ExceptionTypes>,
    /// Indexes of the types, and whether they are thrown explicitly.
    members: BTreeMap<usize, bool>,
}

/// The type of an object that is one of several exceptions.
#[derive(Debug)]
pub struct ExceptionType {
    /// The nearest common superclass, dotted.
    pub class_name: Rc<str>,
    pub set: ExceptionSet,
}

impl ExceptionTypes {
    fn index_of(&self, wanted: &Type) -> usize {
        let mut types = self.0.borrow_mut();
        let known = types.iter().position(|known| is_same_key(known, wanted));
        known.unwrap_or_else(|| {
            types.push(wanted.clone());
            types.len() - 1
        })
    }

    // Sets of different lists can get mixed up, as in the original, so the index can be too large.
    fn get(&self, index: usize) -> Type {
        self.0.borrow().get(index).cloned().unwrap_or_else(Type::throwable)
    }
}

/// Unlike with `equals`, the hash codes keep plain, generic and exception types apart.
fn is_same_key(a: &Type, b: &Type) -> bool {
    std::mem::discriminant(a) == std::mem::discriminant(b) && a.java_equals(b)
}

impl ExceptionSet {
    pub fn new(types: &Rc<ExceptionTypes>) -> Self {
        Self { types: types.clone(), members: BTreeMap::new() }
    }

    pub fn is_empty(&self) -> bool {
        self.members.is_empty()
    }

    pub fn len(&self) -> usize {
        self.members.len()
    }

    /// The types, and whether they are thrown explicitly.
    pub fn iter(&self) -> impl Iterator<Item = (Type, bool)> + '_ {
        self.members.iter().map(|(index, explicit)| (self.types.get(*index), *explicit))
    }

    pub fn add(&mut self, exception: &Type, explicit: bool) {
        *self.members.entry(self.types.index_of(exception)).or_insert(false) |= explicit;
    }

    pub fn add_all(&mut self, other: &Self) {
        for (index, explicit) in &other.members {
            *self.members.entry(*index).or_insert(false) |= explicit;
        }
    }

    pub fn remove(&mut self, exception: &Type) {
        self.members.remove(&self.types.index_of(exception));
    }

    pub fn clear(&mut self) {
        self.members.clear();
    }

    pub fn contains_explicit(&self) -> bool {
        self.members.values().any(|explicit| *explicit)
    }

    /// `ExceptionObjectType.fromExceptionSet`. `common_superclass` fails if a class is missing and
    /// gives `None` if there is none.
    pub fn into_type<E>(
        self,
        mut common_superclass: impl FnMut(&Type, &Type) -> Result<Option<Type>, E>,
    ) -> Result<Type, E> {
        let mut types = self.iter().map(|(exception, _)| exception);
        let Some(mut common) = types.next() else { return Ok(Type::Top) };
        for exception in types {
            match common_superclass(&common, &exception)? {
                Some(superclass) => common = superclass,
                None => {
                    common = Type::throwable();
                    break;
                }
            }
        }
        // An exception type, for one, stays what it is.
        let class_name = match &common {
            Type::Object(name) => name.clone(),
            Type::Generic(generic) => generic.class_name.clone(),
            _ => return Ok(common),
        };
        if &*class_name == THROWABLE {
            return Ok(common);
        }
        Ok(Type::Exception(Rc::new(ExceptionType { class_name, set: self })))
    }
}

impl ExceptionType {
    pub fn java_equals(&self, other: &Self) -> bool {
        self.class_name == other.class_name && self.set.members == other.set.members
    }
}

impl fmt::Display for ExceptionType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("<exception:")?;
        for (i, (exception, _)) in self.set.iter().enumerate() {
            write!(f, "{}{exception}", if i == 0 { "" } else { "," })?;
        }
        f.write_str(">")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iterates_in_order_of_first_sight() {
        let types = Rc::new(ExceptionTypes::default());
        let (a, b) = (Type::of_class("b/B"), Type::of_class("a/A"));
        let mut first = ExceptionSet::new(&types);
        first.add(&a, false);
        first.add(&b, true);
        let mut second = ExceptionSet::new(&types);
        second.add(&b, false);
        second.add(&a, false);
        second.add_all(&first);
        let common = |_: &Type, _: &Type| Ok::<_, ()>(Some(Type::of_class("c/C")));
        assert!(second.contains_explicit());
        assert_eq!(second.into_type(common).unwrap().to_string(), "<exception:b.B,a.A>");
    }
}
