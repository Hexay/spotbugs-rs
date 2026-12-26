//! Port of the rest of `MultiThreadedCodeIdentifierUtils`: which classes threads seem to share.

use super::context::{ClassContext, ACC_SYNCHRONIZED, ACC_SYNTHETIC, ACC_VOLATILE};
use super::method_context::MethodContext;
use crate::analysis::enclosing_class;
use crate::classfile::instructions::{op, Instruction};
use crate::classfile::{Member, MemberRef};
use crate::dataflow::is_huge;

const ATOMIC_PACKAGE: &str = "java/util/concurrent/atomic";

impl ClassContext<'_> {
    /// `isPartOfMultiThreadedCode`: inner classes also count if a class around them does.
    pub fn is_multithreaded(&self) -> bool {
        self.has_locks_or_threads() || {
            let outer = enclosing_class(self.class).filter(|_| self.has_outer_instance());
            outer.is_some_and(|name| {
                let classes = &self.shared.classes;
                let class = classes.problems.check(classes.java_class(name));
                class.is_some_and(|class| ClassContext::new(&class, self.shared).is_multithreaded())
            })
        }
    }

    fn has_outer_instance(&self) -> bool {
        let is_outer = |f: &Member| f.access & ACC_SYNTHETIC != 0 && f.name.starts_with("this$");
        self.class.fields.iter().any(is_outer)
    }

    fn has_locks_or_threads(&self) -> bool {
        self.shared.classes.is_subtype(&self.class.name, "java/lang/Runnable")
            || self.class.fields.iter().any(|field| self.is_threading_field(field))
            || self.class.methods.iter().any(|method| {
                method.access & ACC_SYNCHRONIZED != 0
                    || self.method_with_code(method).is_some_and(|method| method.uses_threading())
            })
    }

    fn is_threading_field(&self, field: &Member) -> bool {
        let class = field.descriptor.strip_prefix('L').and_then(|name| name.strip_suffix(';'));
        field.access & ACC_SYNTHETIC == 0
            && (field.access & ACC_VOLATILE != 0
                || field.descriptor.contains(ATOMIC_PACKAGE)
                || class.is_some_and(|class| self.is_lock(class)))
    }

    fn is_lock(&self, class: &str) -> bool {
        self.shared.classes.is_subtype(class, "java/util/concurrent/locks/Lock")
    }
}

impl MethodContext<'_> {
    fn uses_threading(&self) -> bool {
        let variables = self.code.local_variables().unwrap_or_default();
        if variables.iter().any(|variable| variable.descriptor.contains(ATOMIC_PACKAGE)) {
            return true;
        }
        let ClassContext { class, shared, .. } = self.class;
        !is_huge(class, self.method, self.code.bytecode.len(), shared.effort)
            && self.instructions().flatten().any(|instruction| self.is_threading(&instruction))
    }

    fn is_threading(&self, instruction: &Instruction) -> bool {
        if !(op::INVOKEVIRTUAL..=op::INVOKEINTERFACE).contains(&instruction.opcode) {
            return instruction.opcode == op::MONITORENTER;
        }
        self.member(instruction).is_ok_and(|called| {
            // Looks up the class of every call, which can fail.
            self.class.is_lock(called.class)
                && matches!(called.name, "lock" | "unlock" | "tryLock" | "lockInterruptibly")
                || is_synchronized_collection(called)
        })
    }
}

/// `CollectionAnalysis.isSynchronizedCollection`
pub fn is_synchronized_collection(called: MemberRef) -> bool {
    const KINDS: [&str; 8] = [
        "Collection", "Set", "SortedSet", "NavigableSet", "List", "Map", "SortedMap", "NavigableMap",
    ];
    let kind = called.name.strip_prefix("synchronized");
    called.class == "java/util/Collections" && kind.is_some_and(|kind| KINDS.contains(&kind))
}
