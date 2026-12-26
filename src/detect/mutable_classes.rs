//! Port of `util/MutableClasses`: guesses from method names whether objects of a class can change.
//! The original means to leave out all methods that throw `UnsupportedOperationException`, but
//! `XMethod.isUnsupported` is always false.

use super::context::{ClassContext, ACC_PUBLIC, ACC_STATIC};
use crate::analysis::FoundMethod;
use crate::classfile::instructions::{op, Instructions};
use crate::classfile::reader::Result;
use crate::classfile::{ClassFile, Member, MemberRef};
use crate::stack::return_type;

const SETTER_PREFIXES: [&str; 15] = [
    "set", "put", "add", "insert", "delete", "remove", "erase", "clear", "push", "pop", "enqueue",
    "dequeue", "write", "append", "replace",
];
const IMMUTABLE_PACKAGES: [&str; 4] =
    ["java/math", "java/time", "java/util/function", "java/lang/constant"];
const IMMUTABLE_CLASSES: &[&str] = &[
    "java/lang/String",
    "java/lang/Integer",
    "java/lang/Byte",
    "java/lang/Character",
    "java/lang/Short",
    "java/lang/Boolean",
    "java/lang/Long",
    "java/lang/Double",
    "java/lang/Float",
    "java/lang/StackTraceElement",
    "java/lang/Class",
    "java/lang/ClassLoader",
    "java/io/File",
    "java/awt/Font",
    "java/awt/BasicStroke",
    "java/awt/Color",
    "java/awt/GradientPaint",
    "java/awt/LinearGradientPaint",
    "java/awt/RadialGradientPaint",
    "java/awt/Cursor",
    "java/util/Locale",
    "java/util/UUID",
    "java/net/URL",
    "java/net/URI",
    "java/net/Inet4Address",
    "java/net/Inet6Address",
    "java/net/InetSocketAddress",
    "java/util/OptionalDouble",
    "java/util/OptionalInt",
    "java/util/OptionalLong",
    "java/util/regex/Pattern",
    "java/nio/charset/Charset",
    "java/nio/file/Path",
    "java/security/Permission",
    "java/lang/module/Configuration",
    "java/lang/module/ModuleDescriptor",
    "java/lang/module/ModuleReference",
    "java/lang/module/ResolvedModule",
    "java/lang/Module",
    "java/lang/ModuleLayer",
    "com/google/common/collect/ImmutableBiMap",
    "com/google/common/collect/ImmutableClassToInstanceMap",
    "com/google/common/collect/ImmutableCollection",
    "com/google/common/collect/ImmutableList",
    "com/google/common/collect/ImmutableListMultimap",
    "com/google/common/collect/ImmutableMap",
    "com/google/common/collect/ImmutableMultimap",
    "com/google/common/collect/ImmutableMultiset",
    "com/google/common/collect/ImmutableRangeMap",
    "com/google/common/collect/ImmutableRangeSet",
    "com/google/common/collect/ImmutableSet",
    "com/google/common/collect/ImmutableSetMultimap",
    "com/google/common/collect/ImmutableSortedMap",
    "com/google/common/collect/ImmutableSortedMultiset",
    "com/google/common/collect/ImmutableSortedSet",
    "com/google/common/collect/ImmutableTable",
    "java/util/Collections$EmptyList",
    "java/util/Collections$EmptyMap",
    "java/util/Collections$UnmodifiableNavigableMap$EmptyNavigableMap",
    "java/util/Collections$EmptySet",
    "java/util/Collections$UnmodifiableNavigableSet$EmptyNavigableSet",
    "java/util/ImmutableCollections$AbstractImmutableList",
    "java/util/ImmutableCollections$AbstractImmutableMap",
    "java/util/ImmutableCollections$AbstractImmutableSet",
    "java/util/Collections$SingletonList",
    "java/util/Collections$SingletonMap",
    "java/util/Collections$SingletonSet",
    "java/util/Collections$UnmodifiableList",
    "java/util/Collections$UnmodifiableMap",
    "java/util/Collections$UnmodifiableNavigableMap",
    "java/util/Collections$UnmodifiableSortedMap",
    "java/util/Collections$UnmodifiableSet",
    "java/util/Collections$UnmodifiableNavigableSet",
    "java/util/Collections$UnmodifiableSortedSet",
];

/// `isConstructorLikeMethod`
pub fn is_constructor_like(method: &str) -> bool {
    matches!(
        method,
        "<init>" | "<clinit>" | "clone" | "init" | "initialize" | "dispose" | "finalize" | "this"
            | "_jspInit" | "jspDestroy"
    )
}

/// `looksLikeASetter`
pub fn has_setter_name(method: &str) -> bool {
    SETTER_PREFIXES.iter().any(|prefix| method.starts_with(prefix))
}

impl ClassContext<'_> {
    /// `mutableSignature`
    pub fn is_mutable_type(&self, descriptor: &str) -> bool {
        let class = descriptor.strip_prefix('L').and_then(|name| name.strip_suffix(';'));
        descriptor.starts_with('[') || class.is_some_and(|name| self.is_mutable(name))
    }

    /// `mutableSignature` for a class, whose name is slashed.
    pub fn is_mutable(&self, name: &str) -> bool {
        let package = name.rsplit_once('/').map_or("", |(package, _)| package);
        if IMMUTABLE_PACKAGES.contains(&package) || IMMUTABLE_CLASSES.contains(&name) {
            return false;
        }
        let classes = &self.shared.classes;
        let Some(class) = classes.problems.check(classes.java_class(name)) else { return false };
        let is_marked = has_annotation(self, &class, |annotation| {
            annotation.ends_with("/Immutable;") || annotation == "Ljdk/internal/ValueBased;"
        });
        let is_annotation = || classes.is_instance(name, "java/lang/annotation/Annotation");
        if is_marked || classes.problems.check(is_annotation()) != Some(false) {
            return false;
        }
        let mut lineage = vec![class];
        while let Ok(Some(superclass)) = classes.superclass(&lineage[lineage.len() - 1]) {
            if superclass.name == "java/lang/Object" {
                break;
            }
            lineage.push(superclass);
        }
        !lineage.iter().any(|class| is_immutable_by_contract(self, class))
            && lineage.iter().any(|class| self.has_setter(class))
    }

    fn has_setter(&self, class: &ClassFile) -> bool {
        class.methods.iter().any(|method| {
            method.access & ACC_STATIC == 0
                && !self.is_unsupported(class, method)
                && has_setter_name(&method.name)
                && return_type(&method.descriptor) != format!("L{};", class.name)
                && !self.is_serialization_hook(class, method)
        })
    }

    /// Only for methods that the factory does not know, which the lookup itself changes.
    fn is_unsupported(&self, class: &ClassFile, method: &Member) -> bool {
        let Member { name, descriptor, .. } = method;
        let named = MemberRef { class: &class.name, name, descriptor };
        let shared = self.shared;
        !shared.stack.members.method(&shared.classes, named, false).is_resolved
            && only_throws_unsupported(class, method).unwrap_or(false)
    }

    fn is_serialization_hook(&self, class: &ClassFile, method: &Member) -> bool {
        let is_a = |interface| self.shared.classes.is_subtype(&class.name, interface);
        match (method.name.as_str(), method.descriptor.as_str()) {
            ("writeReplace", "()Ljava/lang/Object;") => is_a("java/io/Serializable"),
            ("writeExternal", "(Ljava/io/ObjectOutput;)V") => {
                method.access & ACC_PUBLIC != 0 && is_a("java/io/Externalizable")
            }
            _ => false,
        }
    }

    /// `looksLikeASetter(XClass, XMethod)` for a method called on a class.
    pub fn looks_like_setter(&self, class: &ClassFile, method: &FoundMethod) -> bool {
        has_setter_name(&method.member().name)
            && class.source_signature() != Some(return_type(&method.member().descriptor))
    }
}

/// `isSingleLineUnsupportedOperationThrower`
fn only_throws_unsupported(class: &ClassFile, method: &Member) -> Result<bool> {
    const EXCEPTION: &str = "java/lang/UnsupportedOperationException";
    let Some(code) = method.code() else { return Ok(false) };
    let instructions = Instructions::new(&code.bytecode).take(6).collect::<Result<Vec<_>>>()?;
    let (created, constructor, descriptor) = match instructions.as_slice() {
        [new, dup, call, throw] => {
            let opcodes = [new, dup, call, throw].map(|instruction| instruction.opcode);
            if opcodes != [op::NEW, op::DUP, op::INVOKESPECIAL, op::ATHROW] {
                return Ok(false);
            }
            (new, call, "()V")
        }
        [new, dup, text, call, throw] => {
            let opcodes = [new, dup, text, call, throw].map(|instruction| instruction.opcode);
            if opcodes != [op::NEW, op::DUP, op::LDC, op::INVOKESPECIAL, op::ATHROW] {
                return Ok(false);
            }
            (new, call, "(Ljava/lang/String;)V")
        }
        _ => return Ok(false),
    };
    let called = class.constants.member(constructor.index())?;
    Ok(class.constants.class_name(created.index())? == EXCEPTION
        && called == MemberRef { class: EXCEPTION, name: "<init>", descriptor })
}

fn is_immutable_by_contract(context: &ClassContext, class: &ClassFile) -> bool {
    matches!(class.name.as_str(), "java/lang/Enum" | "java/lang/Record")
        || has_annotation(context, class, |annotation| {
            annotation == "Lcom/google/errorprone/annotations/Immutable;"
        })
}

fn has_annotation(
    context: &ClassContext,
    class: &ClassFile,
    is_wanted: impl Fn(&str) -> bool,
) -> bool {
    let context = ClassContext::new(class, context.shared);
    let annotations = context.java_annotations(&class.attributes);
    annotations.iter().any(|annotation| is_wanted(&annotation.descriptor))
}
