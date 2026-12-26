//! Port of `RedundantInterfaces`: interfaces that the superclass already implements.

use super::context::ClassContext;
use crate::analysis::MissingClass;
use crate::bugs::{BugReporter, ClassAnnotation, LOW_PRIORITY};
use crate::classfile::reader::Result;
use crate::java::compare_strings;

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    let superclass = class.class.superclass.as_deref();
    let Some(superclass) = superclass.filter(|name| *name != "java/lang/Object") else {
        return Ok(());
    };
    if class.class.interfaces.is_empty() {
        return Ok(());
    }
    let Some(mut redundant) = bugs.check_class(redundant_interfaces(class, superclass)) else {
        return Ok(());
    };
    if redundant.is_empty() {
        return Ok(());
    }
    redundant.sort_by(|a, b| compare_strings(&a.replace('/', "."), &b.replace('/', ".")));
    let mut bug = class.bug("RI_REDUNDANT_INTERFACES", LOW_PRIORITY);
    for interface in redundant {
        bug.annotations.push(class.described_class(interface, ClassAnnotation::INTERFACE_ROLE));
    }
    bugs.report(bug);
    Ok(())
}

fn redundant_interfaces<'c>(
    class: &ClassContext<'c>,
    superclass: &str,
) -> std::result::Result<Vec<&'c String>, MissingClass> {
    let classes = &class.shared.classes;
    // Even if there is no interface to compare with, a missing superclass counts.
    classes.java_class(superclass)?;
    let mut redundant = Vec::new();
    for interface in class.class.interfaces.iter().filter(|i| *i != "java/io/Serializable") {
        classes.java_class(interface)?;
        if classes.is_instance(superclass, interface)? {
            redundant.push(interface);
        }
    }
    Ok(redundant)
}
