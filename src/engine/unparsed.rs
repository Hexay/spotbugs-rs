//! Classes that ASM can read but BCEL cannot. The original takes them for too big, so only the
//! detectors that gather facts look at them, and fail.

use crate::asm;
use crate::bcel::Failure;
use crate::bugs::{BugAnnotation, BugInstance, ClassAnnotation, SourceLine, NORMAL_PRIORITY};
use crate::detect::Shared;
use crate::report::VISIT_CALLERS;

/// `AnalysisContext.isTooBig`, which logs what every use of the class fails with from then on.
pub fn find_failure(name: &str, shared: &Shared) -> Option<Failure> {
    let failure = shared.classes.parse_failure(name, &VISIT_CALLERS)?;
    let what = match failure.is_io_error {
        true => "Could not get class context",
        false => "Error getting class data",
    };
    let problems = &shared.classes.problems;
    problems.log_exception(format!("{what} for {name}"), failure.exception.clone());
    Some(failure)
}

pub fn skipped_class(name: &str, data: &[u8]) -> BugInstance {
    let source_file = asm::read_class(data, &mut asm::Ignored).ok().and_then(|c| c.source_file);
    let class_name = name.replace('/', ".");
    let mut bug = BugInstance::new("SKIPPED_CLASS_TOO_BIG", NORMAL_PRIORITY);
    bug.annotations.push(BugAnnotation::Class(ClassAnnotation {
        class_name: class_name.clone(),
        role: ClassAnnotation::DEFAULT_ROLE,
        java_annotations: Vec::new(),
        source_lines: SourceLine::unknown(class_name, source_file.as_deref()),
    }));
    bug
}
