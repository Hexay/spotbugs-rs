//! Port of `XMLFactoryBypass`: creating XML classes directly instead of through a factory.

use std::collections::HashSet;

use super::context::ClassContext;
use crate::analysis::MissingClass;
use crate::bugs::{BugReporter, LOW_PRIORITY};
use crate::classfile::instructions::{op, Instructions};
use crate::classfile::reader::Result;
use crate::classfile::MemberRef;

const XML_INTERFACES: [&str; 11] = [
    "javax/xml/parsers/DocumentBuilder",
    "org/w3c/dom/Document",
    "javax/xml/parsers/SAXParser",
    "org/xml/sax/XMLReader",
    "org/xml/sax/XMLFilter",
    "javax/xml/transform/Transformer",
    "org/w3c/dom/Attr",
    "org/w3c/dom/CDATASection",
    "org/w3c/dom/Comment",
    "org/w3c/dom/Element",
    "org/w3c/dom/Text",
];

/// `rejected` holds every class seen before that was not reported, whatever the reason was.
pub fn visit(
    rejected: &mut HashSet<String>,
    class: &ClassContext,
    bugs: &mut BugReporter,
) -> Result<()> {
    for method in class.methods_with_code() {
        for instruction in Instructions::new(&method.code.bytecode) {
            let instruction = instruction?;
            if instruction.opcode != op::INVOKESPECIAL {
                continue;
            }
            let called = class.class.constants.member(instruction.index())?;
            if rejected.contains(called.class) {
                continue;
            }
            if bugs.check_class(bypasses_factory(class, called)) == Some(true) {
                let kind = "XFB_XML_FACTORY_BYPASS";
                bugs.report(method.bug_at(kind, LOW_PRIORITY, instruction.pc));
            } else {
                rejected.insert(called.class.to_owned());
            }
        }
    }
    Ok(())
}

fn bypasses_factory(
    class: &ClassContext,
    called: MemberRef,
) -> std::result::Result<bool, MissingClass> {
    let created = called.class;
    if created.starts_with("java/")
        || created.starts_with("javax/")
        || created.ends_with("Adapter")
        || called.name != "<init>"
        || is_same_package_base(&class.class.name, created)
    {
        return Ok(false);
    }
    let classes = &class.shared.classes;
    classes.java_class(created)?;
    classes.superclass(class.class)?;
    if class.class.superclass.as_deref() == Some(created) {
        return Ok(false);
    }
    let interfaces = classes.all_interfaces(created)?;
    Ok(interfaces.iter().any(|i| XML_INTERFACES.contains(&i.name.as_str())))
}

/// Whether both have the first two parts of their package in common.
fn is_same_package_base(a: &str, b: &str) -> bool {
    let base = |name: &str| {
        let parts: Vec<String> = name.splitn(3, '/').map(str::to_owned).collect();
        (parts.len() == 3).then(|| parts[..2].to_vec())
    };
    base(a).is_some_and(|a| base(b) == Some(a))
}
