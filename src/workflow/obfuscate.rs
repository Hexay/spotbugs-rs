//! Port of `workflow/ObfuscateBugs` and `Obfuscate`: `obfuscate`.

use super::collection::Collection;
use super::command_line::CommandLine;
use super::Run;
use crate::bugs::{
    BugAnnotation, BugInstance, ClassAnnotation, FieldAnnotation, LocalVariableAnnotation,
    MethodAnnotation, SourceLine, StringAnnotation, TypeAnnotation,
};
use crate::classfile::descriptor::{argument_types, return_type};
use crate::cli::Stop;
use crate::java::sha1;
use crate::report::ErrorLog;

const COMMAND_LINE: CommandLine = CommandLine {
    usage: "Usage: edu.umd.cs.findbugs.workflow.ObfuscateBugs [options] [<xml results>] ",
    options: &[],
    unlisted: &[],
    files: 0..=2,
    callers: &["edu.umd.cs.findbugs.workflow.ObfuscateBugs.main(ObfuscateBugs.java:82)"],
};

fn main_frame(line: u32) -> String {
    format!("edu.umd.cs.findbugs.workflow.ObfuscateBugs.main(ObfuscateBugs.java:{line})")
}

pub fn main(run: &Run, args: &[String]) -> Result<i32, Stop> {
    let files = COMMAND_LINE.parse(run, args, |_| Ok(()))?;
    let line = if files.is_empty() { 88 } else { 86 };
    let collection = Collection::load(run, files.first().map(String::as_str))
        .map_err(|error| error.uncaught(&main_frame(line)))?;
    let mut result = collection.without_bugs();
    let project = &mut result.project;
    project.source_dirs.clear();
    project.files.clear();
    project.aux_entries.clear();
    result.stats.packages.borrow_mut().clear();
    result.errors = ErrorLog::default();
    for bug in collection.bugs.iter() {
        result.add_unchanged(obfuscated(bug)?);
    }
    result.save(run, files.get(1).map(String::as_str), &main_frame(108))?;
    Ok(0)
}

fn obfuscated(bug: &BugInstance) -> Result<BugInstance, Stop> {
    let annotations = bug.annotations.iter().map(annotation).collect::<Result<_, _>>()?;
    Ok(BugInstance {
        annotations,
        history: bug.history.clone(),
        old_hash: Some(hash(&bug.instance_hash())),
        ..BugInstance::with_pattern(bug.pattern, bug.priority)
    })
}

fn hash(text: &str) -> String {
    sha1(text.as_bytes()).iter().map(|byte| format!("{byte:02x}")).collect()
}

fn file_name(name: &str) -> String {
    match name.rfind('.') {
        Some(dot) => hash(&name[..dot]) + &name[dot..],
        None => hash(name),
    }
}

fn class_name(name: &str) -> String {
    if name.starts_with("java") { name.to_owned() } else { format!("obfuscated.H{}", hash(name)) }
}

fn signature(text: &str) -> Result<String, Stop> {
    let element = text.trim_start_matches('[');
    let brackets = &text[..text.len() - element.len()];
    match element.strip_prefix('L').and_then(|name| name.strip_suffix(';')) {
        Some(name) if name.starts_with("java") => Ok(text.to_owned()),
        Some(name) => Ok(format!("{brackets}Lobfuscated/H{};", hash(name))),
        None if element.len() == 1 && "VZBSCIJDF".contains(element) => Ok(text.to_owned()),
        None => Err(Stop::Unsupported(format!("bad signature: {text}"))),
    }
}

fn method(method: &MethodAnnotation) -> Result<MethodAnnotation, Stop> {
    if method.class_name.starts_with("java") {
        return Ok(method.clone());
    }
    let is_known = matches!(
        (&*method.name, &*method.signature),
        ("hashCode", "()I")
            | ("equals", "(Ljava/lang/Object;)Z")
            | ("compareTo", "(Ljava/lang/Object;)I")
            | ("<init>" | "<clinit>", _)
    );
    let arguments = argument_types(&method.signature).map(signature).collect::<Result<String, _>>()?;
    Ok(MethodAnnotation {
        class_name: class_name(&method.class_name),
        name: if is_known { method.name.clone() } else { hash(&method.name) },
        signature: format!("({arguments}){}", signature(return_type(&method.signature))?),
        java_annotations: Vec::new(),
        source_lines: None,
        ..method.clone()
    })
}

fn annotation(annotation: &BugAnnotation) -> Result<BugAnnotation, Stop> {
    let unknown_lines = |class: &str| SourceLine::unknown(class.to_owned(), None);
    Ok(match annotation {
        BugAnnotation::Class(class) => {
            let name = class_name(&class.class_name);
            BugAnnotation::Class(ClassAnnotation {
                source_lines: unknown_lines(&name),
                class_name: name,
                role: class.role,
                java_annotations: Vec::new(),
            })
        }
        BugAnnotation::Method(it) => BugAnnotation::Method(method(it)?),
        BugAnnotation::Field(field) => {
            let class = class_name(&field.class_name);
            BugAnnotation::Field(FieldAnnotation {
                source_lines: unknown_lines(&class),
                class_name: class,
                name: hash(&field.name),
                signature: signature(&field.signature)?,
                source_signature: None,
                java_annotations: Vec::new(),
                ..field.clone()
            })
        }
        BugAnnotation::SourceLine(line) => {
            let class = class_name(&line.class_name);
            BugAnnotation::SourceLine(SourceLine {
                lines: line.lines,
                bytecode: line.bytecode,
                role: line.role,
                ..SourceLine::unknown(class, Some(&file_name(&line.source_file)))
            })
        }
        BugAnnotation::String(text) => BugAnnotation::String(StringAnnotation {
            value: format!("obfuscated: {}", hash(&text.value)),
            role: text.role,
        }),
        BugAnnotation::Int(int) => BugAnnotation::Int(int.clone()),
        BugAnnotation::LocalVariable(variable) => {
            BugAnnotation::LocalVariable(LocalVariableAnnotation {
                name: hash(&variable.name),
                ..variable.clone()
            })
        }
        BugAnnotation::Type(kind) => BugAnnotation::Type(TypeAnnotation {
            descriptor: signature(&kind.descriptor)?,
            role: kind.role,
            type_parameters: None,
            source_lines: None,
        }),
    })
}
