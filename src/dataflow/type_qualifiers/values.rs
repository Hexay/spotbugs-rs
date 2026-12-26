//! Ports of `TypeQualifierValueSet`, `FlowValue` and `SourceSinkInfo`.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::rc::Rc;

use crate::cfg::{Loadable, Location};
use crate::dataflow::ValueNumber;
use crate::fast_hash::FastMap;
use crate::nullness::When;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlowValue {
    Top,
    Always,
    Never,
    Unknown,
}

#[derive(Debug, Clone, PartialEq)]
pub enum FlowEndKind {
    Parameter { index: usize, local: usize },
    Returned,
    FieldLoad,
    /// Null if there is no value.
    Constant(Option<Loadable>),
    Other,
    Argument,
    Return,
    FieldStore,
}

/// Where a value comes from or goes to.
#[derive(Debug, Clone)]
pub struct FlowEnd {
    pub kind: FlowEndKind,
    pub at: Location,
    pub value: ValueNumber,
    pub when: When,
}

type Ends = Rc<RefCell<Vec<Rc<FlowEnd>>>>;
type EndsByValue = FastMap<ValueNumber, Ends>;

/// What is known about values, and the ends of the flow that tell so.
#[derive(Debug, Default)]
pub struct QualifiedValues {
    pub is_top: bool,
    values: FastMap<ValueNumber, FlowValue>,
    always: EndsByValue,
    never: EndsByValue,
}

impl FlowValue {
    pub fn meet(self, other: Self) -> Self {
        match (self, other) {
            (Self::Top, value) | (value, Self::Top) => value,
            (a, b) if a == b => a,
            _ => Self::Unknown,
        }
    }

    /// Whether a value does not fit what is needed of it later.
    pub fn conflicts(self, needed: Self, is_strict: bool) -> bool {
        match (self, needed) {
            (Self::Top, _) | (_, Self::Top | Self::Unknown) => false,
            (Self::Always, Self::Never) | (Self::Never, Self::Always) => true,
            (a, b) => is_strict && a != b,
        }
    }

    /// `backwardsValueConflictsWithSource`, for what is needed later.
    pub fn excludes(self, source: When, is_strict: bool) -> bool {
        match self {
            Self::Always if is_strict => source != When::Always,
            Self::Never if is_strict => source != When::Never,
            Self::Always => matches!(source, When::Never | When::Maybe),
            Self::Never => matches!(source, When::Always | When::Maybe),
            _ => false,
        }
    }

    /// `Always` or `Never`.
    pub fn certain(self) -> Option<When> {
        match self {
            Self::Always => Some(When::Always),
            Self::Never => Some(When::Never),
            _ => None,
        }
    }
}

impl From<When> for FlowValue {
    fn from(when: When) -> Self {
        match when {
            When::Always => Self::Always,
            When::Never => Self::Never,
            When::Maybe | When::Unknown => Self::Unknown,
        }
    }
}

/// `copy_info` lets values share their ends, but only within a fact.
impl Clone for QualifiedValues {
    fn clone(&self) -> Self {
        let copy = |ends: &EndsByValue| {
            let copied = ends.iter().map(|(value, ends)| (*value, Rc::new((**ends).clone())));
            copied.collect()
        };
        Self {
            is_top: self.is_top,
            values: self.values.clone(),
            always: copy(&self.always),
            never: copy(&self.never),
        }
    }
}

impl QualifiedValues {
    pub fn top() -> Self {
        Self { is_top: true, ..Self::default() }
    }

    pub fn is_same(&self, other: &Self) -> bool {
        self.is_top == other.is_top && (self.is_top || self.values == other.values)
    }

    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }

    pub fn get(&self, value: ValueNumber) -> FlowValue {
        self.values.get(&value).copied().unwrap_or(FlowValue::Top)
    }

    pub fn values(&self) -> impl Iterator<Item = ValueNumber> + '_ {
        self.values.keys().copied()
    }

    /// `getWhereAlways` or `getWhereNever`.
    pub fn ends_with(&self, value: ValueNumber, always: bool) -> Vec<Rc<FlowEnd>> {
        let ends = if always { &self.always } else { &self.never };
        ends.get(&value).map(|ends| ends.borrow().clone()).unwrap_or_default()
    }

    /// `getWhere`
    pub fn ends(&self, value: ValueNumber) -> Vec<Rc<FlowEnd>> {
        match self.get(value) {
            FlowValue::Always => self.ends_with(value, true),
            FlowValue::Never => self.ends_with(value, false),
            _ => Vec::new(),
        }
    }

    pub fn model(&mut self, end: &Rc<FlowEnd>) {
        let flow = FlowValue::from(end.when);
        self.set(end.value, flow);
        match flow {
            FlowValue::Always => add(&mut self.always, end.value, end),
            FlowValue::Never => add(&mut self.never, end.value, end),
            _ => {}
        }
    }

    fn set(&mut self, value: ValueNumber, flow: FlowValue) {
        if flow == FlowValue::Top {
            self.prune(value);
        } else {
            self.values.insert(value, flow);
        }
    }

    pub fn prune(&mut self, value: ValueNumber) {
        self.values.remove(&value);
        self.always.remove(&value);
        self.never.remove(&value);
    }

    pub fn copy_info(&mut self, from: ValueNumber, to: ValueNumber) {
        if let Some(flow) = self.values.get(&from).copied() {
            self.values.insert(to, flow);
        }
        for ends in [&mut self.always, &mut self.never] {
            if let Some(shared) = ends.get(&from).cloned() {
                ends.insert(to, shared);
            }
        }
    }

    pub fn propagate_across_phi(&mut self, from: ValueNumber, to: ValueNumber) {
        self.set(to, self.get(from));
        for ends in [&mut self.always, &mut self.never] {
            let moved = ends.get(&from).map(|ends| ends.borrow().clone()).unwrap_or_default();
            moved.iter().for_each(|end| add(ends, to, end));
        }
        self.prune(from);
    }

    pub fn merge(&mut self, other: &Self) {
        let interesting: BTreeSet<_> = self.values().chain(other.values()).collect();
        for value in interesting {
            self.set(value, self.get(value).meet(other.get(value)));
            let pairs = [(&mut self.always, &other.always), (&mut self.never, &other.never)];
            for (ends, others) in pairs {
                for end in others.get(&value).iter().flat_map(|ends| ends.borrow().clone()) {
                    add(ends, value, &end);
                }
            }
        }
    }
}

/// The original orders them by identity hash codes.
fn add(ends: &mut EndsByValue, value: ValueNumber, end: &Rc<FlowEnd>) {
    let mut ends = ends.entry(value).or_default().borrow_mut();
    if !ends.iter().any(|known| Rc::ptr_eq(known, end)) {
        ends.push(end.clone());
    }
}
