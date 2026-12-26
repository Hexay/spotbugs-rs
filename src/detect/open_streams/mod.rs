//! Port of `FindOpenStream`: streams and database resources that are not closed on all paths.

mod factories;
mod stream;

use super::context::{is_main_method, ClassContext, ACC_STATIC};
use super::method_context::MethodContext;
use crate::bugs::{
    BugAccumulator, BugAnnotation, BugReporter, TypeAnnotation, LOW_PRIORITY, NORMAL_PRIORITY,
};
use crate::cfg::{Location, ENTRY, EXIT};
use crate::classfile::descriptor::{argument_types, size_of};
use crate::classfile::instructions::op;
use crate::classfile::reader;
use crate::dataflow::{MethodAnalyses, ResourceStatus, ResourceValues, Result};
use factories::class_of;
use stream::{Stream, Streams, Tracked};

/// A class that calls no methods of such classes is not looked at.
const NAMES: [&str; 9] = [
    "Stream", "Reader", "Writer", "ZipFile", "JarFile", "DriverManager", "Connection", "Statement",
    "Files",
];

const PARAMETERS: [&str; 8] = [
    "java/io/InputStream",
    "java/io/OutputStream",
    "java/util/zip/ZipFile",
    "java/io/Reader",
    "java/io/Writer",
    "java/sql/Connection",
    "java/sql/Statement",
    "java/sql/ResultSet",
];

const CREATING: [u8; 5] =
    [op::NEW, op::INVOKEINTERFACE, op::INVOKESPECIAL, op::INVOKESTATIC, op::INVOKEVIRTUAL];

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> reader::Result<()> {
    let mut called = class.class.constants.members().filter(|m| m.descriptor.starts_with('('));
    if !called.any(|method| NAMES.iter().any(|name| method.class.contains(name))) {
        return Ok(());
    }
    for method in class.methods_with_code().filter(|method| method.has_opcode(&CREATING)) {
        let mut found = BugAccumulator::default();
        // TODO: log errors other than skipped methods.
        let _ = analyze(&method, &mut found, bugs);
        found.report(bugs);
    }
    Ok(())
}

fn analyze(
    method: &MethodContext,
    found: &mut BugAccumulator,
    bugs: &mut BugReporter,
) -> Result<()> {
    let analyses = method.analyses()?;
    let cfg = &analyses.cfg;
    let classes = &method.class.shared.classes;
    let created = cfg.locations().filter_map(|at| {
        factories::created_by(cfg.code.instruction(at.handle), at, classes)
    });
    let mut all: Vec<Stream> = created.collect();
    if all.is_empty() {
        return Ok(());
    }
    all.extend(parameters(method, &analyses));
    let mut streams = Streams::new(all);
    let mut statuses = Vec::new();
    for index in 0..streams.all.len() {
        let stream = Tracked { streams: &streams, index, classes };
        let is_accurate = analyses.knowledge().effort.is_accurate();
        let values = ResourceValues::new(cfg.clone(), stream, is_accurate);
        statuses.push(analyses.run_separately(values)?.result(EXIT).status);
    }
    let equivalents = streams.resolve_escapes();
    let is_closed = |index: usize| {
        let mut all = equivalents.iter().zip(&statuses);
        all.any(|(class, status)| {
            *class == equivalents[index] && *status == ResourceStatus::Closed
        })
    };
    for (index, stream) in streams.all.iter().enumerate() {
        let (suffix, priority) = match statuses[index] {
            ResourceStatus::Open => ("", NORMAL_PRIORITY),
            ResourceStatus::OpenOnException => ("_EXCEPTION_PATH", LOW_PRIORITY),
            _ => continue,
        };
        let is_open = stream.opened.get().is_some() && !is_closed(index);
        let Some(bug_type) = stream.bug_type.filter(|_| is_open) else { continue };
        if streams.is_uninteresting(index) {
            continue;
        }
        let is_input = stream.base.contains("InputStream") || stream.base.contains("Reader");
        if is_main_method(method.method) && is_input {
            return Ok(());
        }
        let mut bug = method.method_gen_bug(&format!("{bug_type}{suffix}"), priority, cfg);
        let annotation = method.class.type_annotation(&format!("L{};", stream.base));
        if let BugAnnotation::Type(annotation) = annotation {
            let role = TypeAnnotation::CLOSEIT_ROLE;
            bug.annotations.push(BugAnnotation::Type(TypeAnnotation { role, ..annotation }));
        }
        found.add(bug, method.source_line_of(cfg, stream.created), bugs);
    }
    Ok(())
}

/// Streams that the method gets need not be closed, nor those that wrap them.
fn parameters(method: &MethodContext, analyses: &MethodAnalyses) -> Vec<Stream> {
    let mut found = Vec::new();
    let Some(handle) = analyses.cfg.block(ENTRY).first() else { return found };
    let classes = &method.class.shared.classes;
    let mut local = usize::from(method.method.access & ACC_STATIC == 0);
    for kind in argument_types(&method.method.descriptor) {
        if let Some(class) = class_of(kind) {
            for base in PARAMETERS {
                match classes.is_known_subtype(class, base) {
                    Ok(true) => {
                        let at = Location { handle, block: ENTRY };
                        found.push(Stream {
                            is_open_on_creation: true,
                            opened: Some(at).into(),
                            parameter: Some(local),
                            ..Stream::new(at, class, base)
                        });
                        break;
                    }
                    Ok(false) => {}
                    Err(_) => return found,
                }
            }
        }
        local += size_of(kind);
    }
    found
}
