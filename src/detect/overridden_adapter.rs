//! Port of `BadlyOverriddenAdapter`: a listener method with the wrong signature.

use std::collections::HashMap;

use super::context::ClassContext;
use super::method_context::{line_at, line_table};
use crate::bugs::{BugAnnotation, BugInstance, BugReporter, NORMAL_PRIORITY};
use crate::classfile::instructions::Instructions;
use crate::classfile::reader::Result;
use crate::java::JavaHashMap;

/// By method name; `None` for methods that are overridden correctly. The original reuses the table
/// for all classes, which shows in its order.
type Overrides = JavaHashMap<String, Option<BugInstance>>;

pub fn visit(overrides: &mut Overrides, class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    overrides.clear();
    let superclass = class.shared.classes.superclass(class.class);
    let Some(adapter) = bugs.check_class(superclass).flatten() else { return Ok(()) };
    let package = adapter.name.rsplit_once('/').map_or("", |(package, _)| package);
    if !adapter.name.ends_with("Adapter")
        || !matches!(package, "java/awt/event" | "javax/swing/event")
    {
        return Ok(());
    }
    let signatures: HashMap<&str, &str> =
        adapter.methods.iter().map(|m| (m.name.as_str(), m.descriptor.as_str())).collect();
    // The original takes the line at the last instruction of the previously visited method.
    // TODO: for the first method that is a method of the previously visited class.
    let mut stale_pc = 0;
    for method in &class.class.methods {
        let name = method.name.as_str();
        match signatures.get(name).filter(|_| name != "<init>") {
            Some(signature) if *signature == method.descriptor => {
                overrides.insert(name.to_owned(), None);
            }
            Some(_) if !overrides.contains_key(&method.name) => {
                let mut bug = BugInstance::new("BOA_BADLY_OVERRIDDEN_ADAPTER", NORMAL_PRIORITY);
                class.add_class_and_method(method, &mut bug);
                let table = method.code().and_then(line_table);
                let line = table.map_or(-1, |table| line_at(table, stale_pc));
                let pc = stale_pc as i32;
                let line = class.source_line((line, line), (pc, pc));
                bug.annotations.push(BugAnnotation::SourceLine(line));
                overrides.insert(name.to_owned(), Some(bug));
            }
            _ => {}
        }
        if let Some(code) = method.code() {
            for instruction in Instructions::new(&code.bytecode) {
                stale_pc = instruction?.pc;
            }
        }
    }
    overrides.iter_mut().filter_map(|(_, bug)| bug.take()).for_each(|bug| bugs.report(bug));
    Ok(())
}
