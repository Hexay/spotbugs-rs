//! The detectors for `equals` and what belongs to it, and what they tell each other.

mod asymmetric;
mod class_constants;
mod contract;
mod declared;
mod hash_containers;
mod incompatible_types;
mod operands;
mod targets;

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

pub use asymmetric::{report as report_asymmetric, visit as visit_asymmetric};
pub use contract::visit as visit_contract;
pub use hash_containers::report as report_unhashable;
pub use incompatible_types::{Comparison, Compatibility};
pub use operands::visit as visit_operands;

pub const EQUALS: (&str, &str) = ("equals", "(Ljava/lang/Object;)Z");

/// What the first pass finds out about `equals` methods. All class names are slashed.
#[derive(Default)]
pub struct EqualityFacts {
    /// The classes with an `equals` that always returns false, from `EqualsKindSummary`.
    never_equal: RefCell<HashSet<String>>,
    /// `ClassSummary`
    compared: RefCell<HashMap<String, Compared>>,
}

/// The unrelated class with which `equals` compares its argument.
struct Compared {
    class: String,
    is_only_one: bool,
}

impl EqualityFacts {
    /// `mightBeEqualTo`
    pub fn might_be_equal(&self, class: &str, other: &str) -> bool {
        let compared = self.compared.borrow();
        compared.get(class).is_some_and(|known| known.class == other || !known.is_only_one)
    }

    /// `checksForEqualTo`
    fn add_compared(&self, class: &str, other: &str) {
        let mut compared = self.compared.borrow_mut();
        let known = compared
            .entry(class.to_owned())
            .or_insert_with(|| Compared { class: other.to_owned(), is_only_one: true });
        known.is_only_one &= known.class == other;
    }
}
