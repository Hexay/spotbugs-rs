//! What a detector can ask about the class it visits, as in `PreorderVisitor`.

use std::cell::RefCell;
use std::collections::HashSet;
use std::path::PathBuf;

use super::access_methods::{AccessMethods, Caller};
use super::analysis_cache::AnalysisCache;
use super::annotation_retention::AnnotationRetention;
use super::called_methods::CalledMethods;
use super::check_return::CheckReturns;
use super::equality::EqualityFacts;
use super::jcip_annotations::JcipAnnotations;
use super::method_context::MethodContext;
use super::string_passthru::StringPassthru;
use super::type_qualifiers::RelevantQualifiers;
use super::unread_fields::FieldUses;
use crate::analysis::{
    Classes, MemberId, Members, MethodEffects, Obligations, Program, StoredTypes, Subtypes,
};
use crate::bugs::{
    BugAnnotation, BugInstance, ClassAnnotation, FieldAnnotation, MethodAnnotation, SourceInfo,
    UNKNOWN_SOURCE_FILE,
};
use crate::classfile::annotations::{read_annotations, Annotation};
use crate::classfile::{Attribute, ClassFile, Member};
use crate::dataflow::{Effort, Knowledge};
use crate::nullness::Nullness;
use crate::report::ProjectStats;
use crate::stack::StackKnowledge;

pub use super::access_flags::*;

/// What detectors know beyond the class they visit.
pub struct Shared<'a> {
    pub classes: Classes<'a>,
    pub access_methods: AccessMethods,
    pub annotation_retention: AnnotationRetention,
    pub called_methods: CalledMethods,
    pub check_returns: CheckReturns,
    pub effects: MethodEffects,
    /// Nothing unless a detector asks for them.
    pub obligations: Option<Obligations>,
    /// `isFunctionshatMightBeMistakenForProcedures`
    pub mistaken_functions: HashSet<MemberId>,
    pub jcip_annotations: JcipAnnotations,
    pub equality: EqualityFacts,
    /// Slashed names.
    pub reflective_classes: RefCell<HashSet<String>>,
    /// Grows while `UnreadFields` runs, and other detectors read it meanwhile.
    pub field_uses: RefCell<FieldUses>,
    pub relevant_qualifiers: RelevantQualifiers,
    pub stack: StackKnowledge,
    pub subtypes: Subtypes,
    pub nullness: Nullness,
    pub effort: Effort,
    /// `-relaxed`
    pub is_relaxed: bool,
    pub program: &'a Program,
    pub source_info: SourceInfo,
    pub stats: ProjectStats,
    /// Only known with `-useTraining`.
    pub stored_types: StoredTypes,
    pub string_passthru: StringPassthru,
    /// `getDatabaseOutputDir`, which `-train` sets.
    pub training_output: Option<PathBuf>,
}

pub struct ClassContext<'a> {
    pub class: &'a ClassFile,
    /// Dotted.
    pub class_name: String,
    pub source_file: String,
    pub shared: &'a Shared<'a>,
    pub(super) analysis_cache: AnalysisCache,
}

impl<'a> Shared<'a> {
    pub fn knowledge(&self) -> Knowledge<'_> {
        Knowledge {
            classes: &self.classes,
            members: &self.stack.members,
            fields: &self.stack.fields,
            stored_types: &self.stored_types,
            effects: &self.effects,
            subtypes: &self.subtypes,
            nullness: &self.nullness,
            effort: self.effort,
        }
    }

    pub fn new(program: &'a Program, effort: Effort) -> Self {
        let missing: HashSet<&String> = program.missing.iter().collect();
        let found = program.referenced.iter().filter(|name| !missing.contains(name));
        let classes = Classes::new(program);
        let members = Members::new(found.cloned());
        Self {
            // Both look up members, in the order of `updateDatabases`.
            check_returns: CheckReturns::new(&classes, &members),
            nullness: Nullness::new(&classes, &members),
            classes,
            access_methods: AccessMethods::default(),
            annotation_retention: AnnotationRetention::default(),
            called_methods: CalledMethods::default(),
            effects: MethodEffects::default(),
            obligations: None,
            mistaken_functions: HashSet::new(),
            jcip_annotations: JcipAnnotations::default(),
            equality: EqualityFacts::default(),
            reflective_classes: RefCell::default(),
            field_uses: RefCell::default(),
            relevant_qualifiers: RelevantQualifiers::new(),
            stack: StackKnowledge::new(members),
            subtypes: Subtypes::new(program.referenced.clone()),
            effort,
            is_relaxed: false,
            program,
            source_info: SourceInfo::default(),
            stats: ProjectStats::default(),
            stored_types: StoredTypes::default(),
            string_passthru: StringPassthru::default(),
            training_output: None,
        }
    }

    /// For a class of the program, by its dotted name.
    pub fn class_annotation(&self, name: &str) -> Option<BugAnnotation> {
        self.with_class(&name.replace('.', "/"), |class| BugAnnotation::Class(class.annotation()))
    }

    /// `name` is slashed. `None` for a missing class.
    pub fn with_class<T>(&self, name: &str, use_it: impl FnOnce(&ClassContext) -> T) -> Option<T> {
        let class = self.classes.java_class(name).ok()?;
        Some(use_it(&ClassContext::new(&class, self)))
    }
}

impl<'a> ClassContext<'a> {
    pub fn new(class: &'a ClassFile, shared: &'a Shared<'a>) -> Self {
        let source = class.attributes.iter().find_map(|a| match a {
            Attribute::SourceFile(name) => Some(name.as_str()),
            _ => None,
        });
        Self {
            class,
            class_name: class.name.replace('/', "."),
            source_file: source.unwrap_or(UNKNOWN_SOURCE_FILE).to_owned(),
            shared,
            analysis_cache: AnalysisCache::default(),
        }
    }

    pub fn methods_with_code(&'a self) -> impl Iterator<Item = MethodContext<'a>> {
        self.class.methods.iter().filter_map(|method| self.method_with_code(method))
    }

    pub fn method_with_code(&'a self, method: &'a Member) -> Option<MethodContext<'a>> {
        Some(MethodContext { class: self, method, code: method.code()? })
    }

    /// A bug with only the class.
    pub fn bug(&self, kind: &str, priority: i32) -> BugInstance {
        let mut bug = BugInstance::new(kind, priority);
        bug.annotations.push(BugAnnotation::Class(self.annotation()));
        bug
    }

    /// The callers of an access method; empty for any other method.
    pub fn callers(&self, method: &Member) -> &[Caller] {
        self.shared.access_methods.callers(&self.class.name, &method.name, &method.descriptor)
    }

    /// Port of `BugInstance.addClassAndMethod(PreorderVisitor)`. A bug in an access method is
    /// attributed to its callers.
    pub fn add_class_and_method(&self, method: &Member, bug: &mut BugInstance) {
        let callers = self.callers(method);
        for (class, method) in callers {
            bug.annotations.push(BugAnnotation::Class(class.clone()));
            bug.annotations.push(BugAnnotation::Method(method.clone()));
        }
        if !callers.is_empty() {
            return;
        }
        bug.annotations.push(BugAnnotation::Class(self.annotation()));
        bug.annotations.push(BugAnnotation::Method(self.method_annotation(method)));
        if !self.is_user_generated_method(method) {
            bug.priority += 2;
            bug.properties.insert("FOUND_IN_SYNTHETIC_METHOD", "true".to_owned());
        }
    }

    /// `addClass(this).addMethod(getXMethod())`, which treats access methods like any other.
    pub fn bug_in_method(&self, kind: &str, priority: i32, method: &Member) -> BugInstance {
        let mut bug = self.bug(kind, priority);
        bug.annotations.push(BugAnnotation::Method(self.method_annotation(method)));
        bug
    }

    /// `PreorderVisitor.hasInterestingMethod` for `(class, name, descriptor)`.
    pub fn mentions_method(&self, methods: &[(&str, &str, &str)]) -> bool {
        let mut mentioned = self.class.constants.members();
        mentioned.any(|m| methods.contains(&(m.class, m.name, m.descriptor)))
    }

    pub fn annotation(&self) -> ClassAnnotation {
        ClassAnnotation {
            class_name: self.class_name.clone(),
            role: ClassAnnotation::DEFAULT_ROLE,
            java_annotations: self.java_annotation_names(&self.class.attributes),
            source_lines: self.lines_of_class(),
        }
    }

    pub fn method_annotation(&self, method: &Member) -> MethodAnnotation {
        MethodAnnotation {
            class_name: self.class_name.clone(),
            name: method.name.clone(),
            signature: method.descriptor.clone(),
            is_static: method.access & ACC_STATIC != 0,
            role: MethodAnnotation::DEFAULT_ROLE,
            java_annotations: self.java_annotation_names(&method.attributes),
            source_lines: Some(self.lines_of_method(&method.name, &method.descriptor)),
        }
    }

    pub fn field_annotation(&self, field: &Member) -> FieldAnnotation {
        FieldAnnotation {
            class_name: self.class_name.clone(),
            name: field.name.clone(),
            signature: field.descriptor.clone(),
            source_signature: None,
            is_static: field.access & ACC_STATIC != 0,
            role: FieldAnnotation::DEFAULT_ROLE,
            java_annotations: self.java_annotation_names(&field.attributes),
            source_lines: self.line_of_field(&field.name),
        }
    }

    /// Annotations in attribute order. Undecodable attributes count as absent.
    pub fn java_annotations(&self, attributes: &[Attribute]) -> Vec<Annotation> {
        let decoded = attributes.iter().filter_map(|a| match a {
            Attribute::Other { name, data }
                if name == "RuntimeVisibleAnnotations" || name == "RuntimeInvisibleAnnotations" =>
            {
                read_annotations(data, &self.class.constants).ok()
            }
            _ => None,
        });
        decoded.flatten().collect()
    }

    /// `BCELUtil.isSynthetic(JavaClass)`
    pub fn is_synthetic(&self) -> bool {
        is_marked_synthetic(self.class.access, &self.class.attributes)
    }

    /// `Subtypes2.isJSP`
    pub fn is_jsp(&self) -> bool {
        const SUPERTYPES: [&str; 5] = [
            "javax/servlet/jsp/JspPage",
            "jakarta/servlet/jsp/JspPage",
            "org/apache/jasper/runtime/HttpJspBase",
            "javax/servlet/jsp/tagext/SimpleTagSupport",
            "jakarta/servlet/jsp/tagext/SimpleTagSupport",
        ];
        let ClassFile { name, methods, fields, .. } = self.class;
        name.ends_with("_jsp")
            || name.ends_with("_tag")
            || methods.iter().chain(fields).any(|member| member.name.starts_with("_jsp"))
            || SUPERTYPES.iter().any(|supertype| self.shared.classes.is_subtype(name, supertype))
    }

    fn java_annotation_names(&self, attributes: &[Attribute]) -> Vec<String> {
        self.java_annotations(attributes).iter().map(dotted_type).collect()
    }
}

/// `Lorg/a/B;` as `org.a.B`
pub fn dotted_type(annotation: &Annotation) -> String {
    let descriptor = annotation.descriptor.as_str();
    let name = descriptor.strip_prefix('L').and_then(|d| d.strip_suffix(';'));
    name.unwrap_or(descriptor).replace('/', ".")
}

pub use crate::classfile::is_synthetic;
