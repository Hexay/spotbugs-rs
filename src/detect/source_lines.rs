//! The lines of classes and members: those from `-sourceInfo`, or else those of the class files.

use super::context::{ClassContext, Shared};
use super::method_context::line_table;
use crate::bugs::{BugAnnotation, BugInstance, MethodAnnotation, SourceLine};
use crate::classfile::{Member, MemberRef};

const UNKNOWN: (i32, i32) = (-1, -1);

impl ClassContext<'_> {
    pub fn unknown_line(&self) -> SourceLine {
        self.source_line(UNKNOWN, UNKNOWN)
    }

    pub fn source_line(&self, lines: (i32, i32), bytecode: (i32, i32)) -> SourceLine {
        SourceLine {
            lines,
            bytecode,
            ..SourceLine::unknown(self.class_name.clone(), Some(&self.source_file))
        }
    }

    /// `ClassAnnotation.getSourceLinesForClass`
    pub fn lines_of_class(&self) -> SourceLine {
        let tables = self.class.methods.iter().filter_map(|m| m.code().and_then(line_table));
        let lines = || tables.clone().flatten().map(|(_, line)| i32::from(*line));
        let range = self.shared.source_info.of_class(&self.class_name);
        let range = range.or_else(|| lines().min().zip(lines().max()));
        self.source_line(range.unwrap_or(UNKNOWN), UNKNOWN)
    }

    pub fn line_of_field(&self, name: &str) -> SourceLine {
        let lines = self.shared.source_info.of_field(&self.class_name, name);
        self.source_line(lines.unwrap_or(UNKNOWN), UNKNOWN)
    }

    /// `getSourceAnnotationForMethod`, for a method that the class may lack.
    pub fn lines_of_method(&self, name: &str, descriptor: &str) -> SourceLine {
        let mut methods = self.class.methods.iter();
        let method = methods.find(|m| m.name == name && m.descriptor == descriptor);
        let info = &self.shared.source_info;
        if let Some(lines) = info.of_method(&self.class_name, name, descriptor) {
            let code = method.and_then(Member::code);
            let length = code.map_or(-1, |code| code.attribute_length as i32);
            return self.source_line(lines, (0, length));
        }
        let method = method.filter(|_| info.is_empty());
        method.map_or_else(|| self.unknown_line(), |method| self.entire_method(method))
    }

    /// `BugInstance.addMethod(JavaClass, Method)`
    pub fn bug_in_entire_method(&self, kind: &str, priority: i32, method: &Member) -> BugInstance {
        let mut bug = self.bug(kind, priority);
        bug.annotations.push(BugAnnotation::Method(MethodAnnotation {
            source_lines: Some(self.entire_method(method)),
            ..self.method_annotation(method)
        }));
        bug
    }

    /// `forEntireMethod`, which ignores `-sourceInfo`.
    pub fn entire_method(&self, method: &Member) -> SourceLine {
        let table = method.code().and_then(|code| Some((code, line_table(code)?)));
        let Some((code, table)) = table else { return self.unknown_line() };
        let ends = table.first().zip(table.last());
        let lines = ends.map_or(UNKNOWN, |(a, b)| (i32::from(a.1), i32::from(b.1)));
        // The original takes the length of the Code attribute for that of the bytecode.
        self.source_line(lines, (0, code.attribute_length as i32 - 1))
    }
}

/// For classes that are missing, by their slashed names.
impl Shared<'_> {
    pub fn lines_of_missing_class(&self, name: &str) -> SourceLine {
        let line = unknown_line(name);
        with_lines(self.source_info.of_class(&line.class_name), UNKNOWN, line)
    }

    pub fn line_of_missing_field(&self, field: MemberRef) -> SourceLine {
        let line = unknown_line(field.class);
        with_lines(self.source_info.of_field(&line.class_name, field.name), UNKNOWN, line)
    }

    pub fn lines_of_missing_method(&self, method: MemberRef) -> SourceLine {
        let line = unknown_line(method.class);
        let lines =
            self.source_info.of_method(&line.class_name, method.name, method.descriptor);
        with_lines(lines, (0, -1), line)
    }
}

fn unknown_line(class_name: &str) -> SourceLine {
    SourceLine::unknown(class_name.replace('/', "."), None)
}

fn with_lines(lines: Option<(i32, i32)>, bytecode: (i32, i32), line: SourceLine) -> SourceLine {
    match lines {
        Some(lines) => SourceLine { lines, bytecode, ..line },
        None => line,
    }
}
