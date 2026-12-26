//! Bug annotations for classes and members other than the visited ones.

use super::context::{ClassContext, Shared, ACC_STATIC};
use crate::analysis::{MemberId, ProgramPoint};
use crate::bugs::{
    BugAnnotation, ClassAnnotation, FieldAnnotation, MethodAnnotation, SourceLine, TypeAnnotation,
};
use crate::classfile::{Attribute, Member, MemberRef};
use crate::types::Type;

impl Shared<'_> {
    /// The method of a program point and its line.
    pub fn describe_point(
        &self,
        point: &ProgramPoint,
        role: &'static str,
    ) -> Option<(BugAnnotation, SourceLine)> {
        self.with_class(&point.method.class, |class| {
            let method = class.method_with_code(point.method.find_in(&class.class.methods)?)?;
            let line = method.source_line_at(point.pc as usize);
            Some((class.known_method(&point.method, role), line))
        })?
    }
}

impl ClassContext<'_> {
    /// `getXMethod` or `getXField` for a member of this class.
    pub fn member_id(&self, member: &Member) -> MemberId {
        let Member { name, descriptor, access, .. } = member;
        let member = MemberRef { class: &self.class.name, name, descriptor };
        MemberId::declared(member, access & ACC_STATIC != 0)
    }

    /// `lookupSourceFile`, which every annotation starts with. Throws if the class is broken.
    pub fn check_source_file(&self, class: &str) {
        self.shared.classes.check(class);
    }

    /// `name` is slashed.
    pub fn foreign_class(&self, name: &str) -> ClassAnnotation {
        self.check_source_file(name);
        self.with_class(name, |class| class.annotation()).unwrap_or_else(|| ClassAnnotation {
            class_name: name.replace('/', "."),
            role: ClassAnnotation::DEFAULT_ROLE,
            java_annotations: Vec::new(),
            source_lines: self.shared.lines_of_missing_class(name),
        })
    }

    /// `addClass(name).describe(role)`; `name` is slashed.
    pub fn described_class(&self, name: &str, role: &'static str) -> BugAnnotation {
        BugAnnotation::Class(ClassAnnotation { role, ..self.foreign_class(name) })
    }

    /// `FieldAnnotation.fromReferencedField`: names the class in the instruction, even if the
    /// field is inherited.
    pub fn referenced_field(&self, field: MemberRef, is_static: bool) -> FieldAnnotation {
        self.check_source_file(field.class);
        let found = self.with_class(field.class, |class| {
            let named = class.class.fields.iter().find(|f| f.name == field.name);
            let java_annotations = named.map(|f| class.field_annotation(f).java_annotations);
            (java_annotations.unwrap_or_default(), class.line_of_field(field.name))
        });
        let (java_annotations, source_lines) =
            found.unwrap_or_else(|| (Vec::new(), self.shared.line_of_missing_field(field)));
        FieldAnnotation {
            class_name: field.class.replace('/', "."),
            name: field.name.to_owned(),
            signature: field.descriptor.to_owned(),
            source_signature: None,
            is_static,
            role: FieldAnnotation::DEFAULT_ROLE,
            java_annotations,
            source_lines,
        }
    }

    /// `BugInstance.addField(XField)`
    pub fn known_field(&self, field: &MemberId) -> BugAnnotation {
        BugAnnotation::Field(self.referenced_field(MemberId::as_ref(field), field.is_static))
    }

    /// `FieldAnnotation.fromXField` for the field that a value was loaded from.
    pub fn loaded_field(&self, field: &MemberId) -> FieldAnnotation {
        let source_signature = self.with_class(&field.class, |class| {
            let declared = field.find_in(&class.class.fields).filter(|_| field.is_resolved)?;
            declared.attributes.iter().find_map(|attribute| match attribute {
                Attribute::Signature(signature) => Some(signature.clone()),
                _ => None,
            })
        });
        FieldAnnotation {
            source_signature: source_signature.flatten(),
            role: FieldAnnotation::LOADED_FROM_ROLE,
            ..self.referenced_field(field.as_ref(), field.is_static)
        }
    }

    /// `addType(String)`, which keeps the descriptor even if its class name is dotted.
    pub fn type_annotation(&self, descriptor: &str) -> BugAnnotation {
        let class = descriptor.strip_prefix('L').and_then(|name| name.strip_suffix(';'));
        BugAnnotation::Type(TypeAnnotation {
            descriptor: descriptor.to_owned(),
            role: TypeAnnotation::DEFAULT_ROLE,
            type_parameters: None,
            source_lines: class.map(|name| self.foreign_class(&name.replace('.', "/")).source_lines),
        })
    }

    /// `addType(Type).describe(role)`
    pub fn described_type(&self, kind: &Type, role: &'static str) -> BugAnnotation {
        let class = kind.class_name().map(|name| name.replace('.', "/"));
        let type_parameters = match kind {
            Type::Generic(generic) if generic.parameters().is_some() => {
                Some(generic.to_string()[generic.class_name.len()..].to_owned())
            }
            _ => None,
        };
        BugAnnotation::Type(TypeAnnotation {
            descriptor: kind.descriptor(),
            role,
            type_parameters,
            source_lines: class.map(|class| self.foreign_class(&class).source_lines),
        })
    }

    /// `addFoundAndExpectedType`
    pub fn found_and_expected(&self, found: &str, expected: &str) -> [BugAnnotation; 2] {
        let [found, expected] = [found, expected].map(Type::from_descriptor);
        self.found_and_expected_types(&found, &expected)
    }

    pub fn found_and_expected_types(&self, found: &Type, expected: &Type) -> [BugAnnotation; 2] {
        [
            self.described_type(found, TypeAnnotation::FOUND_ROLE),
            self.described_type(expected, TypeAnnotation::EXPECTED_ROLE),
        ]
    }

    /// `MethodAnnotation.fromCalledMethod`. Detectors with an operand stack use the method of the
    /// same name in `MethodContext`.
    pub fn called_method(&self, method: MemberRef, is_static: bool) -> MethodAnnotation {
        self.check_source_file(method.class);
        let classes = &self.shared.classes;
        classes.problems.check(classes.java_class(method.class));
        let found = self.with_class(method.class, |class| {
            let named = class
                .class
                .methods
                .iter()
                .find(|m| m.name == method.name && m.descriptor == method.descriptor);
            let known = named.map(|m| class.method_annotation(m));
            known.map_or_else(
                || (Vec::new(), Some(class.lines_of_method(method.name, method.descriptor))),
                |m| (m.java_annotations, m.source_lines),
            )
        });
        let (java_annotations, source_lines) =
            found.unwrap_or_else(|| (Vec::new(), Some(self.shared.lines_of_missing_method(method))));
        MethodAnnotation {
            class_name: method.class.replace('/', "."),
            name: method.name.to_owned(),
            signature: method.descriptor.to_owned(),
            is_static,
            role: MethodAnnotation::CALLED_ROLE,
            java_annotations,
            source_lines,
        }
    }

    /// `BugInstance.addMethod(XMethod)`
    pub fn known_method(&self, method: &MemberId, role: &'static str) -> BugAnnotation {
        BugAnnotation::Method(MethodAnnotation {
            role,
            ..self.called_method(method.as_ref(), method.is_static)
        })
    }

    /// `BugInstance.addMethod(JavaClassAndMethod)`, which ignores `-sourceInfo`.
    pub fn entire_known_method(&self, method: &MemberId, role: &'static str) -> BugAnnotation {
        let entire_lines = |class: &ClassContext| {
            method.find_in(&class.class.methods).map(|method| class.entire_method(method))
        };
        let source_lines = self.with_class(&method.class, entire_lines).flatten();
        let annotation = self.called_method(method.as_ref(), method.is_static);
        BugAnnotation::Method(MethodAnnotation {
            role,
            source_lines: source_lines.or(annotation.source_lines),
            ..annotation
        })
    }

    fn with_class<T>(&self, name: &str, use_class: impl FnOnce(&ClassContext) -> T) -> Option<T> {
        self.shared.with_class(name, use_class)
    }
}
