//! Port of `FormatStringChecker`: format strings with `\n` instead of `%n`.

use super::context::ClassContext;
use crate::bugs::{BugAnnotation, BugReporter, StringAnnotation, NORMAL_PRIORITY};
use crate::classfile::instructions::op;
use crate::classfile::reader::Result;
use crate::stack::{At, Constant, OpcodeStack};

const ACC_VARARGS: u16 = 0x0080;

#[derive(Clone, Copy, Default, PartialEq)]
enum Stage {
    #[default]
    Start,
    ReadyForFormat,
    ExpectingArgument,
}

/// The original keeps the last three between methods and classes.
#[derive(Default)]
pub struct Search {
    stage: Stage,
    format: String,
    argument_count: i32,
    /// When the array of arguments was created.
    depth: usize,
}

pub fn visit(search: &mut Search, class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    for method in class.methods_with_code() {
        search.stage = Stage::Start;
        let mut scan = method.stack_scan();
        while let Some(at) = scan.next()? {
            if !search.is_formatting(&at, &scan.stack)? || !search.format.contains('\n') {
                continue;
            }
            let mut bug = method.bug("VA_FORMAT_STRING_USES_NEWLINE", NORMAL_PRIORITY);
            let role = StringAnnotation::FORMAT_ROLE;
            let line = method.source_line_at(at.instruction.pc);
            bug.annotations.extend([
                method.called_method(&at, &scan.stack)?,
                BugAnnotation::string_with_role(&search.format, role),
                BugAnnotation::SourceLine(line),
            ]);
            bugs.report(bug);
        }
    }
    Ok(())
}

impl Search {
    /// Follows how a format and its arguments are loaded, up to the call that uses them.
    fn is_formatting(&mut self, at: &At, stack: &OpcodeStack) -> Result<bool> {
        if stack.depth() < self.depth {
            self.stage = Stage::Start;
            self.depth = 0;
        }
        let constant = |offset| stack.item(offset).borrow().constant.clone();
        match (at.opcode(), self.stage) {
            (op::ANEWARRAY, _) if stack.depth() >= 2 => {
                if let (Some(Constant::Int(size)), Some(Constant::String(format))) =
                    (constant(0), constant(1))
                {
                    self.stage = Stage::ReadyForFormat;
                    self.format = format.to_string();
                    self.argument_count = size;
                    self.depth = stack.depth();
                }
            }
            (op::DUP, Stage::ReadyForFormat) => self.stage = Stage::ExpectingArgument,
            (op::AASTORE, Stage::ExpectingArgument) if stack.depth() == self.depth + 3 => {
                let is_argument = match constant(1) {
                    Some(Constant::Int(index)) => (0..self.argument_count).contains(&index),
                    _ => false,
                };
                self.stage = if is_argument { Stage::ReadyForFormat } else { Stage::Start };
            }
            (op::INVOKEVIRTUAL..=op::INVOKEINTERFACE, Stage::ReadyForFormat) => {
                return Ok(stack.depth() == self.depth && takes_format(at)?);
            }
            _ => {}
        }
        Ok(false)
    }
}

fn takes_format(at: &At) -> Result<bool> {
    let constants = &at.subject.class.constants;
    let called = constants.member(at.instruction.index())?;
    let is_formatter = match called.class {
        "java/util/Formatter" | "java/lang/String" => called.name == "format",
        class => {
            (class == "java/io/PrintStream" || class.ends_with("Writer"))
                && matches!(called.name, "format" | "printf")
        }
    };
    let accepts_variable_arguments = || {
        let found = at.found_method().ok().flatten();
        found.map_or(true, |found| found.member().access & ACC_VARARGS != 0)
    };
    Ok(is_formatter
        && called.descriptor.contains("Ljava/lang/String;[Ljava/lang/Object;)")
        && accepts_variable_arguments()
        || called.class.ends_with("Logger") && called.name.ends_with("fmt")
        || called.class == "java/lang/String"
            && called.name == "formatted"
            && called.descriptor == "([Ljava/lang/Object;)Ljava/lang/String;")
}
