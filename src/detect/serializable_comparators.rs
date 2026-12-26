//! Port of `ComparatorIdiom`: comparators that are not serializable.

use super::context::{ClassContext, Shared, ACC_ABSTRACT, ACC_FINAL};
use crate::analysis::{is_local_or_anonymous, MissingClass};
use crate::bugs::{BugReporter, LOW_PRIORITY, NORMAL_PRIORITY};
use crate::classfile::reader::Result;
use crate::classfile::ClassFile;

const ACC_INTERFACE: u16 = 0x0200;
const LIKELY: f64 = 0.9;
/// The original has several values below `LIKELY`, but they all lead to the same report.
const UNLIKELY: f64 = 0.0;

type Likelihood = std::result::Result<f64, MissingClass>;

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    let is_a = |supertype| class.shared.classes.is_subtype(&class.class.name, supertype);
    if !is_a("java/util/Comparator")
        || is_local_or_anonymous(&class.class.name)
        || is_a("java/io/Serializable")
        || !is_concrete(class.class)
    {
        return Ok(());
    }
    let mut serializable = 1.0;
    for field in &class.class.fields {
        if field.name.starts_with("this$") {
            return Ok(());
        }
        let Ok(likelihood) = deep_serializable(class.shared, &field.descriptor) else {
            serializable = UNLIKELY;
            break;
        };
        serializable *= likelihood;
    }
    let priority = if serializable < LIKELY { LOW_PRIORITY } else { NORMAL_PRIORITY };
    bugs.report(class.bug("SE_COMPARATOR_SHOULD_BE_SERIALIZABLE", priority));
    Ok(())
}

/// `DeepSubtypeAnalysis.isDeepSerializable`: how likely a value of a type can be serialized.
fn deep_serializable(shared: &Shared, descriptor: &str) -> Likelihood {
    let element = descriptor.trim_start_matches('[');
    let Some(name) = element.strip_prefix('L').and_then(|e| e.strip_suffix(';')) else {
        return Ok(1.0);
    };
    if name == "java/lang/Object" {
        return Ok(0.99);
    }
    let class = shared.classes.get(name)?;
    let direct = deep_instance_of(shared, &class, "java/io/Serializable")?;
    if direct >= LIKELY || class.access & ACC_FINAL != 0 || is_concrete(&class) {
        return Ok(direct);
    }
    let collection = deep_instance_of(shared, &class, "java/util/Collection")?;
    let map = deep_instance_of(shared, &class, "java/util/Map")?;
    Ok(collection.max(map) * 0.95)
}

/// `Analyze.deepInstanceOf` for an interface as the supertype.
fn deep_instance_of(shared: &Shared, class: &ClassFile, supertype: &str) -> Likelihood {
    let classes = &shared.classes;
    if classes.is_instance(&class.name, supertype)? {
        return Ok(1.0);
    }
    if !classes.is_instance(supertype, &class.name)? && class.access & ACC_FINAL != 0 {
        return Ok(UNLIKELY);
    }
    let known = shared.subtypes.all(classes, &class.name);
    let instances = shared.subtypes.all(classes, supertype);
    let mut others = known.difference(&instances);
    let has_other = others.any(|name| classes.get(name).is_ok_and(|class| is_concrete(&class)));
    Ok(if known.is_disjoint(&instances) || has_other { UNLIKELY } else { 0.99 })
}

fn is_concrete(class: &ClassFile) -> bool {
    class.access & (ACC_INTERFACE | ACC_ABSTRACT) == 0
}
