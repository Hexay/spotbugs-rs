//! Port of `FindUncalledPrivateMethods`.

use std::collections::HashSet;

use super::context::{ClassContext, ACC_PRIVATE, ACC_STATIC, ACC_SYNTHETIC};
use super::nests::nest_mates;
use crate::bugs::{BugAnnotation, BugInstance, BugReporter, LOW_PRIORITY, NORMAL_PRIORITY};
use crate::classfile::annotations::ElementValue;
use crate::classfile::reader::Result;
use crate::classfile::{Constant, ConstantPool, Member};
use crate::java::table_order;

const JAVA_11: u16 = 55;
const CALLED_BY_CONTAINER: [&str; 4] = [
    "Ljavax/annotation/PostConstruct;",
    "Ljavax/annotation/PreDestroy;",
    "Ljakarta/annotation/PostConstruct;",
    "Ljakarta/annotation/PreDestroy;",
];

/// Calls of methods of one class, by name and descriptor.
#[derive(Default)]
struct Calls {
    methods: HashSet<(String, String)>,
    lower_case_names: HashSet<String>,
}

impl Calls {
    fn add(&mut self, name: &str, descriptor: &str) {
        self.methods.insert((name.to_owned(), descriptor.to_owned()));
        self.lower_case_names.insert(name.to_lowercase());
    }
}

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    let calls = find_calls(class, bugs)?;
    let test_sources = test_source_names(class);
    let parts = class.class_name.split(['$', '+', '.']);
    let simple_name = parts.filter(|part| !part.is_empty()).last().unwrap_or_default();
    let candidates = class.class.methods.iter().filter(|method| is_candidate(class, method));
    let candidates: Vec<&Member> = candidates.collect();
    let hash = |method: &&Member| BugAnnotation::Method(class.method_annotation(method)).java_hash();
    let hashes: Vec<i32> = candidates.iter().map(hash).collect();
    for index in table_order(&hashes, hashes.len()) {
        let method = candidates[index];
        let (name, descriptor) = (&method.name, &method.descriptor);
        let is_test_source = method.access & ACC_STATIC != 0
            && descriptor.starts_with("()")
            && test_sources.contains(name);
        if calls.methods.contains(&(name.clone(), descriptor.clone()))
            || name == simple_name && descriptor == "()V"
            || is_test_source
        {
            continue;
        }
        // Another method of almost the same name is called.
        let is_likely_mistake =
            name.encode_utf16().count() > 1 && calls.lower_case_names.contains(&name.to_lowercase());
        let priority = if is_likely_mistake { NORMAL_PRIORITY } else { LOW_PRIORITY };
        let mut bug = BugInstance::new("UPM_UNCALLED_PRIVATE_METHOD", priority);
        bug.annotations.push(BugAnnotation::Class(class.annotation()));
        bug.annotations.push(BugAnnotation::Method(class.method_annotation(method)));
        bugs.report(bug);
    }
    Ok(())
}

fn is_candidate(class: &ClassContext, method: &Member) -> bool {
    const SPECIAL: [&str; 7] = [
        "writeReplace",
        "readResolve",
        "readObject",
        "readObjectNoData",
        "writeObject",
        "<init>",
        "<clinit>",
    ];
    const TRACING: [&str; 4] = ["debug", "Debug", "trace", "Trace"];
    method.access & ACC_PRIVATE != 0
        && method.access & ACC_SYNTHETIC == 0
        && !SPECIAL.contains(&&*method.name)
        && !TRACING.iter().any(|part| method.name.contains(part))
        && !class
            .java_annotations(&method.attributes)
            .iter()
            .any(|a| CALLED_BY_CONTAINER.contains(&&*a.descriptor))
}

fn find_calls(class: &ClassContext, bugs: &BugReporter) -> Result<Calls> {
    let own = &class.class.name;
    let mut calls = Calls::default();
    for method in class.methods_with_code() {
        for instruction in method.instructions() {
            let instruction = instruction?;
            if instruction.is_call() {
                let called = method.member(&instruction)?;
                if called.class == own {
                    calls.add(called.name, called.descriptor);
                }
            }
        }
    }
    let constants = &class.class.constants;
    for constant in constants.iter() {
        if let Constant::MethodHandle { kind: 5..=9, reference } = constant {
            let handled = constants.member(*reference)?;
            // The name counts even if it is a method of another class.
            calls.lower_case_names.insert(handled.name.to_lowercase());
            if handled.class == own {
                calls.add(handled.name, handled.descriptor);
            }
        }
    }
    if class.class.major >= JAVA_11 {
        for name in nest_mates(class, bugs)? {
            let mate = bugs.check_class(class.shared.classes.java_class(&name));
            if let Some(mate) = mate.filter(|_| name != *own) {
                add_calls_of_nest_mate(own, &mate.constants, &mut calls)?;
            }
        }
    }
    Ok(calls)
}

fn add_calls_of_nest_mate(own: &str, constants: &ConstantPool, calls: &mut Calls) -> Result<()> {
    for constant in constants.iter() {
        if let Constant::Methodref { class, name_and_type } = constant {
            let (name, descriptor) = constants.name_and_type(*name_and_type)?;
            calls.lower_case_names.insert(name.to_lowercase());
            let owner = constants.class_name(*class)?.trim_start_matches('[');
            let element = owner.strip_prefix('L').and_then(|o| o.strip_suffix(';'));
            if element.unwrap_or(owner) == own {
                calls.add(name, descriptor);
            }
        }
    }
    Ok(())
}

/// Methods that a JUnit 5 `@MethodSource` refers to, by default the one with the name of the test.
fn test_source_names(class: &ClassContext) -> HashSet<String> {
    let mut names = HashSet::new();
    for method in &class.class.methods {
        for annotation in class.java_annotations(&method.attributes) {
            if annotation.descriptor != "Lorg/junit/jupiter/params/provider/MethodSource;" {
                continue;
            }
            let values = annotation.elements.iter().filter(|(name, _)| name == "value");
            let named: Vec<String> = values.flat_map(|(_, value)| strings(value)).collect();
            if named.is_empty() {
                names.insert(method.name.clone());
            }
            names.extend(named);
        }
    }
    names
}

fn strings(value: &ElementValue) -> Vec<String> {
    let ElementValue::Array(values) = value else { return Vec::new() };
    let text = values.iter().filter_map(ElementValue::as_str);
    let parts = text.flat_map(|text| text.split(','));
    parts.filter(|part| !part.is_empty()).map(str::to_owned).collect()
}
