//! Port of `FindNoSideEffectMethods`.

mod class_visit;
mod graph;
mod known;
mod method_visit;
mod result;

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use super::context::{ClassContext, ACC_STATIC};
use crate::analysis::MemberId;
use crate::bugs::BugReporter;
use crate::classfile::reader::Result;
use crate::classfile::{Member, MemberRef};

type MethodId = Rc<MemberId>;

/// `SideEffectStatus`, as what is known so far.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    SideEffect,
    /// Changes at most the object of the method.
    ObjectOnly { is_sure: bool },
    NoSideEffect { is_sure: bool },
}

#[derive(Clone, PartialEq)]
pub enum Target {
    This,
    New,
    Other,
    /// A field that only refers to objects that the class creates, as far as is known.
    Field(Rc<MemberId>),
}

#[derive(Clone, PartialEq)]
pub struct Call {
    method: MethodId,
    target: Target,
}

#[derive(Default)]
pub struct EffectCollector {
    statuses: HashMap<MethodId, Status>,
    /// The calls that a status depends on.
    calls: HashMap<MethodId, Vec<Call>>,
    static_getters: HashSet<MethodId>,
    useless_candidates: HashSet<MethodId>,
}

pub fn visit(
    collector: &mut EffectCollector,
    class: &ClassContext,
    _: &mut BugReporter,
) -> Result<()> {
    class_visit::visit(collector, class)
}

impl Status {
    const PURE: Self = Self::NoSideEffect { is_sure: true };

    fn is_sure(self) -> bool {
        !matches!(self, Self::ObjectOnly { is_sure: false } | Self::NoSideEffect { is_sure: false })
    }

    fn with_certainty(self, is_sure: bool) -> Self {
        match self {
            Self::SideEffect => self,
            Self::ObjectOnly { .. } => Self::ObjectOnly { is_sure },
            Self::NoSideEffect { .. } => Self::NoSideEffect { is_sure },
        }
    }

    fn to_object_only(self) -> Self {
        match self {
            Self::NoSideEffect { is_sure } => Self::ObjectOnly { is_sure },
            _ => self,
        }
    }
}

fn method_id(class: &str, method: &Member) -> MethodId {
    let Member { name, descriptor, access, .. } = method;
    let method = MemberRef { class, name, descriptor };
    MemberId::declared(method, access & ACC_STATIC != 0).into()
}

/// The method as the instruction names it, which is not always the one that runs.
fn referenced_method(method: MemberRef, is_static: bool) -> MethodId {
    MemberId::declared(method, is_static).into()
}

fn static_initializer(class: &str) -> MethodId {
    referenced_method(MemberRef { class, name: "<clinit>", descriptor: "()V" }, true)
}

fn returns_nothing(method: &MemberId) -> bool {
    method.descriptor.ends_with(")V")
}
