//! How much a cast that may fail matters.

use super::operand::{Check, Relation};
use crate::bugs::{BugAnnotation, LOW_PRIORITY, NORMAL_PRIORITY};
use crate::classfile::MemberRef;
use crate::detect::context::{ACC_ABSTRACT, ACC_INTERFACE, ACC_PRIVATE, ACC_PUBLIC};
use crate::detect::method_context::MethodContext;

pub struct DoubtfulCast<'c, 'a> {
    pub method: &'c MethodContext<'a>,
    pub relation: &'c Relation,
    pub check: Check,
    pub source: Option<&'c BugAnnotation>,
    pub is_parameter: bool,
    pub is_returned: bool,
    pub follows_generic_call: bool,
}

impl DoubtfulCast<'_, '_> {
    pub fn pattern(&self, value_source: Option<&BugAnnotation>) -> &'static str {
        if self.is_returned || matches!(value_source, Some(BugAnnotation::Method(_))) {
            "BC_UNCONFIRMED_CAST_OF_RETURN_VALUE"
        } else if self.relation.is_to_concrete_collection() {
            "BC_BAD_CAST_TO_CONCRETE_COLLECTION"
        } else if self.relation.is_to_abstract_collection() {
            "BC_BAD_CAST_TO_ABSTRACT_COLLECTION"
        } else {
            "BC_UNCONFIRMED_CAST"
        }
    }

    /// `None` if it should not be reported. The size of a surrounding `try` is not considered yet.
    pub fn priority(&self) -> Option<i32> {
        let Self { relation, method, .. } = self;
        let is_local = matches!(self.source, Some(BugAnnotation::LocalVariable(_)));
        let mut priority = NORMAL_PRIORITY;
        match self.check {
            Check::Several if !is_local => return None,
            Check::Same | Check::Several => priority += 1,
            Check::None | Check::Other => {}
        }
        priority += match relation.likelihood {
            likely if likely > 0.75 => 2,
            likely if likely > 0.5 => 1,
            likely if likely > 0.25 => 0,
            _ => -1,
        };
        let to_concrete = relation.is_to_concrete_collection();
        let to_abstract = relation.is_to_abstract_collection();
        let class = &method.class.class.name;
        let is_related = [&relation.operand, &relation.target].map(|c| class.starts_with(&c.name));
        priority += i32::from(is_related.contains(&true));
        priority += i32::from(relation.target.access & ACC_INTERFACE != 0 && !to_abstract);
        priority -= i32::from(to_concrete && relation.is_from_very_abstract_collection());
        if priority <= LOW_PRIORITY
            && !to_abstract
            && !to_concrete
            && relation.operand.access & (ACC_INTERFACE | ACC_ABSTRACT) != 0
        {
            priority += 1;
        }
        if method.method.name == "compareTo" {
            priority += 1;
        } else if method.method.access & ACC_PUBLIC != 0
            && self.is_parameter
            && is_local
            && self.check != Check::Same
        {
            priority -= 1;
        }
        if self.is_returned && self.follows_generic_call
            || priority == LOW_PRIORITY && self.is_from_own_method()
        {
            return None;
        }
        Some(if self.is_returned { priority.max(LOW_PRIORITY) } else { priority })
    }

    /// Whether the value comes from a private or static method.
    fn is_from_own_method(&self) -> bool {
        let Some(BugAnnotation::Method(source)) = self.source else { return false };
        let class = source.class_name.replace('.', "/");
        let called =
            MemberRef { class: &class, name: &source.name, descriptor: &source.signature };
        let shared = self.method.class.shared;
        let called = shared.stack.members.method(&shared.classes, called, source.is_static);
        let class = shared.classes.get(&called.class).ok().filter(|_| called.is_resolved);
        let declared = class.as_ref().and_then(|class| called.find_in(&class.methods));
        called.is_static || declared.is_some_and(|method| method.access & ACC_PRIVATE != 0)
    }
}
