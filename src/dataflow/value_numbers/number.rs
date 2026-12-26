//! Ports of `ValueNumber`, `ValueNumberFactory`, `ValueNumberCache` and `MergeTree`.

use std::collections::{BTreeSet, VecDeque};
use std::fmt;

use crate::cfg::Handle;
use crate::fast_hash::FastMap;
use crate::java::JavaHash;

/// Two words with the same number have the same value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ValueNumber {
    pub number: i32,
    pub flags: i32,
}

#[derive(Default)]
pub struct ValueNumbers {
    allocated: Vec<ValueNumber>,
    /// By dotted class name.
    class_objects: FastMap<String, ValueNumber>,
    outputs: FastMap<(Handle, Vec<ValueNumber>), Vec<ValueNumber>>,
    pub merges: MergeTree,
}

/// Which numbers were merged into others.
#[derive(Default)]
pub struct MergeTree {
    inputs: FastMap<ValueNumber, BTreeSet<i32>>,
}

impl ValueNumber {
    pub const RETURN_VALUE: i32 = 1;
    pub const ARRAY_VALUE: i32 = 2;
    pub const CLASS_OBJECT: i32 = 4;
    pub const PHI_NODE: i32 = 8;
    pub const CONSTANT_VALUE: i32 = 16;

    pub fn has_flag(self, flag: i32) -> bool {
        self.flags & flag == flag
    }

    /// The flags that all have, with that of a merged value. -1 if there is none.
    pub(super) fn merged_flags(values: impl IntoIterator<Item = Self>) -> i32 {
        values.into_iter().fold(-1, |flags, value| match (flags, value.flags) {
            (-1, other) | (other, -1) => other,
            (a, b) => a & b,
        })
    }

}

impl JavaHash for ValueNumber {
    fn java_hash(&self) -> i32 {
        self.number.wrapping_mul(17).wrapping_add(self.flags)
    }
}

/// `ValueNumber.toString`, which ends with a comma.
impl fmt::Display for ValueNumber {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.flags {
            0 => write!(f, "{},", self.number),
            flags => write!(f, "{}({flags}),", self.number),
        }
    }
}

impl ValueNumbers {
    pub fn fresh(&mut self, flags: i32) -> ValueNumber {
        let value = ValueNumber { number: self.allocated.len() as i32, flags };
        self.allocated.push(value);
        value
    }

    pub fn for_number(&self, number: i32) -> ValueNumber {
        self.allocated[number as usize]
    }

    /// `name` is slashed or dotted.
    pub fn class_object(&mut self, name: &str) -> ValueNumber {
        let name = name.replace('/', ".");
        if let Some(known) = self.class_objects.get(&name) {
            return *known;
        }
        let value = self.fresh(ValueNumber::CLASS_OBJECT);
        self.class_objects.insert(name, value);
        value
    }

    pub fn class_name(&self, value: ValueNumber) -> Option<&str> {
        self.class_objects.iter().find(|(_, v)| **v == value).map(|(name, _)| name.as_str())
    }

    /// The same numbers whenever an instruction is given the same input.
    pub(super) fn outputs(
        &mut self,
        handle: Handle,
        inputs: Vec<ValueNumber>,
        count: usize,
        flags: i32,
    ) -> Vec<ValueNumber> {
        let key = (handle, inputs);
        if let Some(known) = self.outputs.get(&key) {
            return known.clone();
        }
        let outputs: Vec<_> = (0..count).map(|_| self.fresh(flags)).collect();
        self.outputs.insert(key, outputs.clone());
        outputs
    }

    pub fn transitive_inputs(&self, output: ValueNumber) -> BTreeSet<i32> {
        let mut visited = BTreeSet::new();
        let mut result = BTreeSet::new();
        let mut work = VecDeque::from([output]);
        while let Some(value) = work.pop_front() {
            visited.insert(value.number);
            for input in self.merges.inputs.get(&value).into_iter().flatten() {
                result.insert(*input);
                if !visited.contains(input) {
                    work.push_back(self.for_number(*input));
                }
            }
        }
        result
    }
}

impl MergeTree {
    pub(super) fn add(&mut self, input: ValueNumber, output: ValueNumber) {
        self.inputs.entry(output).or_default().insert(input.number);
    }

    pub fn transitive_outputs(&self, input: i32) -> BTreeSet<i32> {
        let mut visited = BTreeSet::new();
        let mut result = BTreeSet::new();
        let mut work = VecDeque::from([input]);
        while let Some(value) = work.pop_front() {
            visited.insert(value);
            for (output, inputs) in &self.inputs {
                if inputs.contains(&value) && result.insert(output.number) {
                    work.push_back(output.number);
                }
            }
        }
        result
    }
}
