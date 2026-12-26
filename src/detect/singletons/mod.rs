//! Port of `MultipleInstantiationsOfSingletons`: singletons of which there can be several.

mod instance_store;

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use super::context::{
    ClassContext, ACC_ABSTRACT, ACC_ENUM, ACC_INTERFACE, ACC_PRIVATE, ACC_PUBLIC, ACC_STATIC,
    ACC_SYNCHRONIZED,
};
use super::method_context::MethodContext;
use crate::analysis::{MemberId, MethodFacts};
use crate::bugs::{BugInstance, BugReporter, NORMAL_PRIORITY};
use crate::classfile::instructions::op;
use crate::classfile::reader::Result;
use crate::classfile::{ClassFile, Member};
use crate::stack::{At, Item, OpcodeStack};
use instance_store::{is_lazy_store, merges_creation_and_reload};

const CLONE: (&str, &str) = ("clone", "()Ljava/lang/Object;");

/// What the methods of a class do with its instances.
#[derive(Default)]
struct Instances {
    /// The last private static field of its own type that got a new object.
    field: Option<MemberId>,
    is_lazy: bool,
    set_eagerly: HashSet<MemberId>,
    getters: HashMap<MemberId, MemberId>,
    has_factory: bool,
    clone_only_throws_unsupported: bool,
    using_monitor: Vec<MemberId>,
    calls: HashMap<MemberId, Vec<MemberId>>,
}

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    let interfaces = class.shared.classes.all_interfaces(&class.class.name);
    let interfaces = bugs.check_class(interfaces).unwrap_or_default();
    let mut instances = Instances::default();
    for method in class.methods_with_code() {
        let mut scan = method.stack_scan();
        while let Some(at) = scan.next()? {
            instances.see(&method, &at, &scan.stack)?;
        }
    }
    instances.report(class, &interfaces, bugs);
    Ok(())
}

fn is(method: &Member, wanted: (&str, &str)) -> bool {
    (&*method.name, &*method.descriptor) == wanted
}

/// The access flags of a method of any class.
fn access_of(class: &ClassContext, method: &MemberId) -> u16 {
    let class = class.shared.classes.get(&method.class).ok();
    let declared = class.as_ref().and_then(|class| method.find_in(&class.methods));
    declared.map_or(0, |method| method.access)
}

fn is_instance_field(class: &ClassFile, field: &MemberId, access: u16) -> bool {
    access & ACC_PRIVATE != 0 && field.is_static && field.descriptor == format!("L{};", class.name)
}

fn is_created_here(class: &ClassFile, value: &Item) -> bool {
    value.returned_by().is_some_and(|called| called.name == "<init>" && called.class == class.name)
}

impl Instances {
    fn see(&mut self, method: &MethodContext, at: &At, stack: &OpcodeStack) -> Result<()> {
        let (class, member) = (method.class, method.method);
        let has_value = stack.depth() > 0;
        let value = stack.item(0);
        let value = value.borrow();
        match at.opcode() {
            op::PUTSTATIC => {
                let Some(field) = method.found_field(&at.instruction)? else { return Ok(()) };
                if !is_instance_field(class.class, &field.id, field.access) {
                    return Ok(());
                }
                if member.name == "<clinit>" {
                    self.set_eagerly.insert(MemberId::clone(&field.id));
                }
                if !has_value {
                    return Ok(());
                }
                if is_created_here(class.class, &value) {
                    self.is_lazy |= is_lazy_store(method, &field, at.pc()).unwrap_or(false);
                    self.field = Some(MemberId::clone(&field.id));
                } else if member.name != "<clinit>"
                    && *field.id.descriptor == *value.signature
                    && merges_creation_and_reload(method, &field.id, at.pc()).unwrap_or(false)
                {
                    self.is_lazy = true;
                    self.field = Some(MemberId::clone(&field.id));
                }
            }
            op::ATHROW if member.name == "clone" && has_value => {
                self.clone_only_throws_unsupported |= only_throws(class.class, member)
                    && &*value.signature == "Ljava/lang/CloneNotSupportedException;";
            }
            op::ARETURN if has_value => {
                let is_public_static =
                    member.access & ACC_PUBLIC != 0 && member.access & ACC_STATIC != 0;
                let members = &class.shared.stack.members;
                let is_instance = |field: &&MemberId| {
                    let field = members.field_with_access(
                        &class.shared.classes,
                        MemberId::as_ref(field),
                        field.is_static,
                    );
                    is_instance_field(class.class, &field.id, field.access)
                };
                if let Some(field) = value.field().filter(is_instance).filter(|_| is_public_static)
                {
                    self.getters.insert(field.clone(), class.member_id(member));
                } else if member.access & ACC_PRIVATE == 0
                    && !matches!(&*member.name, "<init>" | "<clinit>")
                    && !is(member, CLONE)
                {
                    self.has_factory |= is_created_here(class.class, &value);
                }
            }
            op::MONITORENTER => self.using_monitor.push(class.member_id(member)),
            op::INVOKEVIRTUAL | op::INVOKESPECIAL | op::INVOKESTATIC | op::INVOKEINTERFACE => {
                if let Ok(Some(called)) = at.found_method() {
                    self.calls.entry(class.member_id(member)).or_default().push(called.id);
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn report(&self, class: &ClassContext, interfaces: &[Rc<ClassFile>], bugs: &mut BugReporter) {
        let ClassFile { methods, access, superclass, .. } = class.class;
        let is_constructor = |method: &&Member| method.name == "<init>";
        let getter = self.field.as_ref().and_then(|field| self.getters.get(field));
        let is_set = self.is_lazy
            || self.field.as_ref().is_some_and(|field| self.set_eagerly.contains(field));
        let looks_like_singleton = || {
            !methods.iter().filter(is_constructor).any(|method| method.access & ACC_PUBLIC != 0)
                && !self.has_factory
                && getter.is_some()
                && is_set
                && access & (ACC_ABSTRACT | ACC_INTERFACE) == 0
                && superclass.as_deref() != Some("java/lang/Record")
        };
        if !class.class.name.ends_with("Singleton") && !looks_like_singleton() {
            return;
        }
        let bug = |kind: &str| class.bug(kind, NORMAL_PRIORITY);
        let bug_in = |kind: &str, method: &Member| class.bug_in_method(kind, NORMAL_PRIORITY, method);
        let mut constructors = methods.iter().filter(is_constructor);
        if let Some(constructor) = constructors.find(|method| method.access & ACC_PRIVATE == 0) {
            let kind = "SING_SINGLETON_HAS_NONPRIVATE_CONSTRUCTOR";
            bugs.report(class.bug_in_entire_method(kind, NORMAL_PRIORITY, constructor));
        }
        let unsafe_getter = getter
            .filter(|getter| self.is_lazy && !self.is_synchronized(class, getter))
            .and_then(|getter| getter.find_in(methods));
        if let Some(getter) = unsafe_getter {
            bugs.report(bug_in("SING_SINGLETON_GETTER_NOT_SYNCHRONIZED", getter));
        }
        let clone = methods.iter().rev().find(|method| is(method, CLONE));
        let implements = |name: &str| interfaces.iter().any(|interface| interface.name == name);
        let with_clone = |kind: &str| -> BugInstance {
            clone.map_or_else(|| bug(kind), |clone| bug_in(kind, clone))
        };
        let can_clone = !self.clone_only_throws_unsupported;
        if can_clone && implements("java/lang/Cloneable") {
            let is_direct = class.class.interfaces.iter().any(|name| name == "java/lang/Cloneable");
            bugs.report(if is_direct {
                with_clone("SING_SINGLETON_IMPLEMENTS_CLONEABLE")
            } else {
                bug("SING_SINGLETON_INDIRECTLY_IMPLEMENTS_CLONEABLE")
            });
        } else if can_clone && clone.is_some() {
            bugs.report(with_clone("SING_SINGLETON_IMPLEMENTS_CLONE_METHOD"));
        }
        // TODO: the original loads an enum into its own virtual machine to count the constants. That
        // only works for those of the JDK and of the libraries of SpotBugs.
        if access & ACC_ENUM == 0 && implements("java/io/Serializable") {
            bugs.report(bug("SING_SINGLETON_IMPLEMENTS_SERIALIZABLE"));
        }
    }

    /// `hasSynchronized`: also if a called method is synchronized.
    fn is_synchronized(&self, class: &ClassContext, method: &MemberId) -> bool {
        let mut visited = HashSet::new();
        let mut work = vec![method];
        while let Some(method) = work.pop() {
            if !visited.insert(method) {
                continue;
            }
            if access_of(class, method) & ACC_SYNCHRONIZED != 0
                || self.using_monitor.contains(method)
            {
                return true;
            }
            work.extend(self.calls.get(method).into_iter().flatten());
        }
        false
    }
}

/// `cloneOnlyThrowsException`, which is about the last `clone()` visited so far.
fn only_throws(class: &ClassFile, method: &Member) -> bool {
    let visited = class.methods.iter().take_while(|m| !std::ptr::eq(*m, method));
    let clones = visited.chain([method]).filter(|method| is(method, CLONE));
    clones.last().is_some_and(|m| MethodFacts::of(class, m).is_unconditional_thrower)
}
