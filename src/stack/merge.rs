//! Port of `OpcodeStack.Item.merge` and `OpcodeStack.mergeLists`.

use std::rc::Rc;

use super::constant::Constant;
use super::item::{Item, ItemRef, Items};
use super::kind::SpecialKind::*;

/// Returns one of the two items themselves where the original does, since later changes to an item
/// show wherever it is shared.
pub fn merge(a: &ItemRef, b: &ItemRef) -> ItemRef {
    if a == b {
        return a.clone();
    }
    match (a.borrow().special_kind, b.borrow().special_kind) {
        (TypeOnly, kind) if kind != TypeOnly => b.clone(),
        (kind, TypeOnly) if kind != TypeOnly => a.clone(),
        _ => combine(&a.borrow(), &b.borrow()).into_ref(),
    }
}

/// Merges the common prefix into the first list; tells whether that changed it.
pub fn merge_lists(into: &mut Items, from: &Items) -> bool {
    let mut changed = false;
    for (old, new) in into.iter_mut().zip(from) {
        let merged = match (&*old, new) {
            (Some(old), Some(new)) => merge(old, new),
            (Some(_), None) | (None, None) => continue,
            (None, Some(new)) => new.clone(),
        };
        let is_same = old.as_ref().is_some_and(|old| Rc::ptr_eq(old, &merged) || *old == merged);
        if !is_same {
            *old = Some(merged);
            changed = true;
        }
    }
    changed
}

fn combine(a: &Item, b: &Item) -> Item {
    // Whatever the two disagree on keeps the value of `new Item()`.
    let mut merged = Item::null();
    merged.is_initial_parameter = a.is_initial_parameter && b.is_initial_parameter;
    merged.is_null = a.is_null && b.is_null;
    merged.set_could_be_zero(a.could_be_zero() || b.could_be_zero());
    if a.pc == b.pc {
        merged.pc = a.pc;
    }
    if a.signature == b.signature || b.is_null && !a.is_null {
        merged.signature = a.signature.clone();
    } else if a.is_null {
        merged.signature = b.signature.clone();
    }
    if a.constant == b.constant {
        merged.constant = a.constant.clone();
    }
    let empty = Some(Constant::string(""));
    if a.source == b.source || a.constant != empty && b.constant == empty {
        merged.source = a.source.clone();
    } else if a.constant == empty {
        merged.source = b.source.clone();
    }
    if a.user_value == b.user_value {
        merged.user_value = a.user_value;
    }
    if a.register == b.register {
        merged.register = a.register;
    }
    if a.field_loaded_from_register == b.field_loaded_from_register {
        merged.field_loaded_from_register = a.field_loaded_from_register;
    }
    let either = |kind| a.special_kind == kind || b.special_kind == kind;
    if either(ServletRequestTainted) {
        let tainted = if a.is_tainted() { a } else { b };
        merged.special_kind = ServletRequestTainted;
        merged.injection = tainted.injection.clone();
    } else if a.special_kind == b.special_kind {
        merged.special_kind = a.special_kind;
    } else if either(NastyFloatMath) {
        merged.special_kind = NastyFloatMath;
    } else if either(FloatMath) {
        merged.special_kind = FloatMath;
    }
    merged
}

#[cfg(test)]
mod tests {
    use super::*;

    fn merged(a: Item, b: Item) -> Item {
        merge(&a.into_ref(), &b.into_ref()).borrow().clone()
    }

    #[test]
    fn keeps_what_both_agree_on() {
        let merged = merged(Item::int(0), Item::int(5));
        assert_eq!((&*merged.signature, merged.constant.clone()), ("I", None));
        assert!(merged.could_be_zero() && !merged.is_null);
    }

    #[test]
    fn null_takes_the_other_type() {
        let string = Item::new("Ljava/lang/String;");
        for merged in [merged(Item::null(), string.clone()), merged(string, Item::null())] {
            assert_eq!(&*merged.signature, "Ljava/lang/String;");
            assert!(!merged.is_null);
        }
    }

    #[test]
    fn type_only_items_give_way() {
        let known = Item::int(3).into_ref();
        let merged = merge(&Item::type_only("I").into_ref(), &known);
        assert!(Rc::ptr_eq(&merged, &known));
    }

    #[test]
    fn lists_merge_their_common_prefix() {
        let one = |value| vec![Some(Item::int(value).into_ref())];
        let mut into = one(1);
        assert!(!merge_lists(&mut into, &one(1)));
        assert!(merge_lists(&mut into, &one(2)));
        assert!(!merge_lists(&mut into, &Vec::new()));
        assert_eq!(into.len(), 1);
    }
}
