//! Port of `FindUnsyncGet`: a synchronized setter with a getter that is not.

use super::context::{ClassContext, Shared, ACC_PRIVATE, ACC_STATIC, ACC_SYNCHRONIZED};
use crate::bugs::{BugAnnotation, BugInstance, BugReporter, MethodAnnotation, NORMAL_PRIORITY};
use crate::classfile::reader::Result;
use crate::java::JavaHashMap;

const ACC_NATIVE: u16 = 0x0100;

/// Of the class visited last, whose bugs the original reports when it visits the next one.
#[derive(Default)]
pub struct Properties {
    /// The bug without its methods.
    bug: Option<BugInstance>,
    /// Of overloaded methods the last one counts.
    getters: JavaHashMap<String, MethodAnnotation>,
    setters: JavaHashMap<String, MethodAnnotation>,
}

pub fn visit(found: &mut Properties, class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    report(found, class.shared, bugs);
    found.bug = Some(class.bug("UG_SYNC_SET_UNSYNC_GET", NORMAL_PRIORITY));
    let hidden = ACC_PRIVATE | ACC_STATIC | ACC_NATIVE;
    for method in class.class.methods.iter().filter(|m| m.access & hidden == 0) {
        let is_synchronized = method.access & ACC_SYNCHRONIZED != 0;
        let (properties, prefix) =
            if is_synchronized { (&mut found.setters, "set") } else { (&mut found.getters, "get") };
        if let Some(property) = method.name.strip_prefix(prefix) {
            properties.insert(property.to_owned(), class.method_annotation(method));
        }
    }
    Ok(())
}

pub fn report(found: &mut Properties, _: &Shared, bugs: &mut BugReporter) {
    let Some(empty_bug) = found.bug.take() else { return };
    let mut common = JavaHashMap::for_set_copy(found.getters.len());
    common.extend(found.getters.keys().map(|property| (property.clone(), ())));
    for property in common.keys() {
        let methods = found.getters.get(property).zip(found.setters.get(property));
        let Some((getter, setter)) = methods else { continue };
        let mut bug = empty_bug.clone();
        bug.annotations.extend([getter, setter].map(|m| BugAnnotation::Method(m.clone())));
        bugs.report(bug);
    }
    found.getters.clear();
    found.setters.clear();
}
