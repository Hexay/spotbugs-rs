use std::collections::HashSet;
use std::rc::Rc;

use super::graph::Summary;
use super::known::{changed_argument, is_object_only, is_pure};
use super::method_visit;
use super::{method_id, static_initializer, Call, EffectCollector, MethodId, Status, Target};
use crate::analysis::MemberId;
use crate::classfile::instructions::op;
use crate::classfile::reader::Result;
use crate::classfile::{Code, Member, MemberRef};
use crate::detect::context::{
    is_synthetic, ClassContext, ACC_ABSTRACT, ACC_ENUM, ACC_FINAL, ACC_PRIVATE, ACC_PROTECTED,
    ACC_PUBLIC, ACC_STATIC,
};
use crate::detect::method_context::MethodContext;
use crate::java::JavaHashMap;

const ACC_NATIVE: u16 = 0x0100;

/// Bodies that subclasses are expected to replace.
const STUBS: &[&[u8]] = &[
    &[op::RETURN],
    &[op::ICONST_0, op::IRETURN],
    &[op::ICONST_1, op::IRETURN],
    &[op::ICONST_M1, op::IRETURN],
    &[op::LCONST_0, op::LRETURN],
    &[op::FCONST_0, op::FRETURN],
    &[op::DCONST_0, op::DRETURN],
    &[op::ACONST_NULL, op::ARETURN],
    &[op::ALOAD_0, op::ARETURN],
    &[op::ALOAD_1, op::ARETURN],
];

pub struct ClassVisit<'a> {
    pub class: &'a ClassContext<'a>,
    subtypes: Vec<String>,
    /// Fields of this class that so far only refer to objects that it creates.
    pub allowed_fields: HashSet<Rc<MemberId>>,
    /// Methods whose status depends on those fields.
    pub changing_methods: Vec<MethodId>,
}

pub fn visit(collector: &mut EffectCollector, class: &ClassContext) -> Result<()> {
    let name = &class.class.name;
    let mut subtypes = Vec::new();
    if class.class.access & (ACC_FINAL | ACC_ENUM) == 0 {
        let all = class.shared.subtypes.all_in_order(&class.shared.classes, name);
        subtypes.extend(all.iter().filter(|subtype| *subtype != name).cloned());
    }
    let allowed = class.class.fields.iter().filter(|field| {
        field.access & ACC_STATIC == 0
            && field.access & (ACC_PRIVATE | ACC_FINAL) != 0
            && field.descriptor.starts_with(['L', '['])
    });
    let allowed_fields = allowed.map(|field| method_id(name, field)).collect();
    let mut visit = ClassVisit { class, subtypes, allowed_fields, changing_methods: Vec::new() };
    for method in &class.class.methods {
        visit.visit_method(collector, method)?;
    }
    visit.settle_changing_methods(collector);
    let initializer = static_initializer(name);
    if !collector.statuses.contains_key(&initializer) {
        let mut summary = Summary::new(Status::PURE);
        visit.add_superclass_initializer(collector, &mut summary);
        collector.store(&initializer, summary);
    }
    Ok(())
}

impl ClassVisit<'_> {
    fn visit_method(&mut self, collector: &mut EffectCollector, method: &Member) -> Result<()> {
        let id = method_id(&self.class.class.name, method);
        let (mut summary, is_done) = self.summarize_declaration(collector, method, &id);
        if let Some(code) = method.code() {
            let context = MethodContext { class: self.class, method, code };
            return self.visit_code(collector, &context, &id, summary, is_done);
        }
        if is_done {
            summary.may_be_useless = false;
            collector.store(&id, summary);
        }
        Ok(())
    }

    /// `visit(Method)`: the status, and whether the instructions do not matter any more.
    fn summarize_declaration(
        &self,
        collector: &EffectCollector,
        method: &Member,
        id: &MethodId,
    ) -> (Summary, bool) {
        const DIRECT: u16 = ACC_STATIC | ACC_PRIVATE | ACC_FINAL;
        let class = self.class;
        let name = class.class.name.as_str();
        let classes = &class.shared.classes;
        if is_pure(id) {
            return (Summary::new(Status::PURE), true);
        }
        let object_only = Status::ObjectOnly { is_sure: true };
        let mut summary =
            Summary::new(if is_object_only(id) { object_only } else { Status::PURE });
        if method.access & ACC_NATIVE != 0 || changed_argument(id, classes).is_some() {
            return (Summary::new(Status::SideEffect), true);
        }
        if method.name == "<clinit>" {
            self.add_superclass_initializer(collector, &mut summary);
        }
        let mut is_implemented = false;
        if method.access & DIRECT == 0 && method.name != "<init>" {
            for subtype in &self.subtypes {
                let wanted = MemberRef { class: subtype, ..id.as_ref().as_ref() };
                if let Some(found) = classes.find_declared_method(wanted, false) {
                    is_implemented = true;
                    let call = Call { method: found.id.into(), target: Target::This };
                    summary.add_call(call, &collector.statuses, None);
                }
            }
        }
        let is_abstract = method.access & ACC_ABSTRACT != 0;
        if is_abstract {
            let is_unknown = !is_implemented
                || name.ends_with("Visitor")
                || name.ends_with("Listener")
                || name.ends_with("Builder")
                || name.starts_with("java/sql/")
                || name == "java/util/concurrent/Future" && !method.name.starts_with("is")
                || name == "java/lang/Process" && method.name == "exitValue";
            if is_unknown {
                summary.status = Status::SideEffect;
            } else if is_object_only(id) {
                summary.status = object_only;
            } else if !method.exceptions().is_empty() {
                summary.status = Status::SideEffect;
            }
        }
        let is_settled = summary.status == Status::SideEffect || summary.status == object_only;
        (summary, is_settled || is_abstract)
    }

    fn visit_code(
        &mut self,
        collector: &mut EffectCollector,
        method: &MethodContext,
        id: &MethodId,
        mut summary: Summary,
        is_done: bool,
    ) -> Result<()> {
        let Code { bytecode, .. } = method.code;
        if matches!(bytecode[..], [op::GETSTATIC, _, _, op::ARETURN]) {
            collector.static_getters.insert(id.clone());
            self.store(collector, id, summary);
            return Ok(());
        }
        if self.is_replaceable_stub(method, id) {
            summary.status = Status::SideEffect;
            self.store(collector, id, summary);
            return Ok(());
        }
        if is_done {
            self.store(collector, id, summary);
            return Ok(());
        }
        if collector.statuses.contains_key(id) {
            return Ok(());
        }
        summary.may_be_useless = !matches!(method.method.name.as_str(), "<init>" | "<clinit>")
            && !is_synthetic(method.method)
            && super::returns_nothing(id);
        method_visit::visit(self, &collector.statuses, method, id, &mut summary)?;
        if summary.may_be_useless
            && bytecode.len() > 1
            && matches!(summary.status, Status::NoSideEffect { .. })
        {
            collector.useless_candidates.insert(id.clone());
        }
        self.store(collector, id, summary);
        Ok(())
    }

    fn store(&mut self, collector: &mut EffectCollector, id: &MethodId, summary: Summary) {
        if summary.status.is_sure() {
            self.changing_methods.retain(|method| method != id);
        }
        collector.store(id, summary);
    }

    fn is_replaceable_stub(&self, method: &MethodContext, id: &MethodId) -> bool {
        const VISIBLE: u16 = ACC_PUBLIC | ACC_PROTECTED;
        let access = method.method.access;
        STUBS.contains(&method.code.bytecode.as_slice())
            && access & (ACC_STATIC | ACC_FINAL) == 0
            && access & VISIBLE != 0
            && self.class.class.source_access() & VISIBLE != 0
            && (id.class.ends_with("Visitor")
                || id.class.ends_with("Listener")
                || !self.has_other_implementations(id))
    }

    fn has_other_implementations(&self, id: &MethodId) -> bool {
        let shared = self.class.shared;
        let overridden = shared.classes.super_methods(id);
        let mut declaring = JavaHashMap::new();
        for method in std::iter::once(&**id).chain(overridden.iter().map(|method| &method.id)) {
            declaring.insert(method.clone(), ());
        }
        let is_implemented_in = |subtype: &String| {
            let wanted = MemberRef { class: subtype, ..id.as_ref().as_ref() };
            let found = shared.classes.find_declared_method(wanted, false);
            *subtype != id.class && found.is_some_and(|m| m.member().access & ACC_ABSTRACT == 0)
        };
        // Every query counts, because later ones get the remembered answers.
        let subtypes: Vec<_> = declaring
            .keys()
            .map(|method| shared.subtypes.all_in_order(&shared.classes, &method.class))
            .collect();
        subtypes.iter().any(|subtypes| subtypes.iter().any(is_implemented_in))
    }

    fn add_superclass_initializer(&self, collector: &EffectCollector, summary: &mut Summary) {
        let superclass = self.class.class.superclass.as_deref();
        if let Some(superclass) = superclass.filter(|name| *name != "java/lang/Object") {
            let call = Call { method: static_initializer(superclass), target: Target::This };
            summary.add_call(call, &collector.statuses, None);
        }
    }

    /// After the last method it is clear which fields only refer to objects of the class.
    fn settle_changing_methods(&self, collector: &mut EffectCollector) {
        for method in &self.changing_methods {
            let Some(calls) = collector.calls.get(method) else { continue };
            let mut summary = Summary::new(collector.statuses[method].with_certainty(true));
            for call in calls {
                let target = match &call.target {
                    Target::Field(field) if self.allowed_fields.contains(field) => Target::This,
                    Target::Field(_) => Target::Other,
                    target => target.clone(),
                };
                let call = Call { method: call.method.clone(), target };
                summary.add_call(call, &collector.statuses, None);
            }
            collector.store(method, summary);
        }
    }
}
