//! Ports of the `writeXML` methods of the bug annotations.

use super::XmlOutput;
use crate::bugs::{
    BugAnnotation, BugInstance, ClassAnnotation, FieldAnnotation, IntAnnotation,
    LocalVariableAnnotation, MethodAnnotation, SourceLine, StringAnnotation, TypeAnnotation,
    UNKNOWN_SOURCE_FILE,
};

pub fn write_annotation(
    xml: &mut XmlOutput,
    bug: &BugInstance,
    annotation: &BugAnnotation,
    messages: bool,
) {
    let message = messages.then(|| annotation.message());
    let message = message.as_deref();
    match annotation {
        BugAnnotation::Class(class) => {
            write_class(xml, class, message, messages && is_same(bug.primary_class(), class));
        }
        BugAnnotation::Method(method) => {
            write_method(xml, method, message, messages && is_same(bug.primary_method(), method));
        }
        BugAnnotation::Field(field) => {
            write_field(xml, field, message, messages && is_same(bug.primary_field(), field));
        }
        BugAnnotation::SourceLine(line) => {
            let first = bug.primary_source_line();
            let is_primary = is_same(Some(first), line) || line.is_repeated && line.is_equal(first);
            let primary = messages && is_primary;
            write_source_line(xml, line, message, primary);
        }
        BugAnnotation::String(string) => {
            xml.start_tag("String");
            xml.attribute("value", &string.value);
            write_role(xml, string.role, StringAnnotation::DEFAULT_ROLE);
            finish_value(xml, "String", message);
        }
        BugAnnotation::Int(int) => {
            xml.start_tag("Int");
            xml.attribute("value", int.value);
            write_role(xml, int.role, IntAnnotation::DEFAULT_ROLE);
            finish_value(xml, "Int", message);
        }
        BugAnnotation::LocalVariable(variable) => {
            xml.start_tag("LocalVariable");
            xml.attribute("name", &variable.name);
            xml.attribute("register", variable.register);
            xml.attribute("pc", variable.pc);
            write_role(xml, variable.role, LocalVariableAnnotation::DEFAULT_ROLE);
            finish_value(xml, "LocalVariable", message);
        }
        BugAnnotation::Type(kind) => {
            xml.start_tag("Type");
            xml.attribute("descriptor", &kind.descriptor);
            write_role(xml, kind.role, TypeAnnotation::DEFAULT_ROLE);
            if let Some(parameters) = &kind.type_parameters {
                xml.attribute("typeParameters", parameters);
            }
            match &kind.source_lines {
                Some(line) => {
                    xml.stop_tag();
                    write_member_line(xml, line, message);
                    write_message(xml, message);
                    xml.close_tag("Type");
                }
                None => finish_value(xml, "Type", message),
            }
        }
    }
}

/// Written with messages for a bug without a source line of its own.
pub fn write_synthetic_line(xml: &mut XmlOutput, line: &SourceLine) {
    line.is_synthetic.set(true);
    if let Some(mark) = &line.synthetic_mark {
        mark.set(true);
    }
    write_source_line(xml, line, Some(&line_message(line)), false);
}

/// Identity, not equality: only one of two equal annotations is primary.
fn is_same<T>(primary: Option<&T>, annotation: &T) -> bool {
    primary.is_some_and(|p| std::ptr::eq(p, annotation))
}

fn write_class(xml: &mut XmlOutput, class: &ClassAnnotation, message: Option<&str>, primary: bool) {
    xml.start_tag("Class");
    xml.attribute("classname", &class.class_name);
    write_primary(xml, primary);
    write_java_annotations(xml, &class.java_annotations);
    write_role(xml, class.role, ClassAnnotation::DEFAULT_ROLE);
    xml.stop_tag();
    write_member_line(xml, &class.source_lines, message);
    write_message(xml, message);
    xml.close_tag("Class");
}

fn write_method(
    xml: &mut XmlOutput,
    method: &MethodAnnotation,
    message: Option<&str>,
    primary: bool,
) {
    xml.start_tag("Method");
    xml.attribute("classname", &method.class_name);
    xml.attribute("name", &method.name);
    xml.attribute("signature", &method.signature);
    xml.attribute("isStatic", method.is_static);
    write_primary(xml, primary);
    write_role(xml, method.role, MethodAnnotation::DEFAULT_ROLE);
    write_java_annotations(xml, &method.java_annotations);
    let Some(line) = &method.source_lines else {
        return finish_value(xml, "Method", message);
    };
    xml.stop_tag();
    write_source_line(xml, line, None, false);
    write_message(xml, message);
    xml.close_tag("Method");
}

fn write_field(xml: &mut XmlOutput, field: &FieldAnnotation, message: Option<&str>, primary: bool) {
    xml.start_tag("Field");
    xml.attribute("classname", &field.class_name);
    xml.attribute("name", &field.name);
    xml.attribute("signature", &field.signature);
    if let Some(signature) = &field.source_signature {
        xml.attribute("sourceSignature", signature);
    }
    xml.attribute("isStatic", field.is_static);
    write_primary(xml, primary);
    write_role(xml, field.role, FieldAnnotation::DEFAULT_ROLE);
    write_java_annotations(xml, &field.java_annotations);
    xml.stop_tag();
    write_member_line(xml, &field.source_lines, message);
    write_message(xml, message);
    xml.close_tag("Field");
}

/// The source line inside a class or field, with a message of its own if that has one.
fn write_member_line(xml: &mut XmlOutput, line: &SourceLine, member_message: Option<&str>) {
    let message = member_message.map(|_| line_message(line));
    write_source_line(xml, line, message.as_deref(), false);
}

fn line_message(line: &SourceLine) -> String {
    BugAnnotation::SourceLine(line.clone()).message()
}

fn write_source_line(
    xml: &mut XmlOutput,
    line: &SourceLine,
    message: Option<&str>,
    primary: bool,
) {
    xml.start_tag("SourceLine");
    xml.attribute("classname", &line.class_name);
    write_primary(xml, primary);
    let numbers = [
        ("start", line.lines.0),
        ("end", line.lines.1),
        ("startBytecode", line.bytecode.0),
        ("endBytecode", line.bytecode.1),
    ];
    for (name, value) in numbers.into_iter().filter(|(_, value)| *value >= 0) {
        xml.attribute(name, value);
    }
    if line.source_file != UNKNOWN_SOURCE_FILE {
        xml.attribute("sourcefile", &line.source_file);
        xml.attribute("sourcepath", line.source_path());
        if let Some(path) = xml.relative_sources.and_then(|sources| sources.path_of(line)) {
            xml.attribute("relSourcepath", path);
        }
    }
    write_role(xml, line.role, SourceLine::DEFAULT_ROLE);
    if line.is_synthetic.get() || line.synthetic_mark.as_ref().is_some_and(|mark| mark.get()) {
        xml.attribute("synthetic", "true");
    }
    finish_value(xml, "SourceLine", message);
}

/// Ends a start tag: with a message inside, or as an empty element.
fn finish_value(xml: &mut XmlOutput, name: &str, message: Option<&str>) {
    if message.is_some() {
        xml.stop_tag();
        write_message(xml, message);
        xml.close_tag(name);
    } else {
        xml.stop_empty_tag();
    }
}

fn write_primary(xml: &mut XmlOutput, primary: bool) {
    if primary {
        xml.attribute("primary", "true");
    }
}

fn write_role(xml: &mut XmlOutput, role: &str, default: &str) {
    if role != default {
        xml.attribute("role", role);
    }
}

fn write_java_annotations(xml: &mut XmlOutput, names: &[String]) {
    if !names.is_empty() {
        xml.attribute("classAnnotationNames", names.join(","));
    }
}

fn write_message(xml: &mut XmlOutput, message: Option<&str>) {
    if let Some(message) = message {
        xml.text_element("Message", message);
    }
}
