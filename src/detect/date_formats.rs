//! Port of `DateFormatStringChecker`: date formats with letters that do not belong together.

use super::context::ClassContext;
use super::method_context::MethodContext;
use crate::bugs::{BugAnnotation, BugInstance, BugReporter, StringAnnotation, NORMAL_PRIORITY};
use crate::classfile::instructions::op;
use crate::classfile::reader::Result;
use crate::classfile::MemberRef;
use crate::java::JavaHashMap;
use crate::stack::{At, Constant, OpcodeStack};

/// A format with any of the `triggers` breaks the rule if it has none of the `letters` although
/// they are required, or one although they are not.
struct Rule {
    triggers: &'static str,
    letters: &'static str,
    is_required: bool,
    /// Formats with this letter are fine.
    exception: Option<char>,
}

const RULES: [Rule; 12] = [
    Rule { is_required: true, ..forbidden("hK", "aB") },
    forbidden("Hk", "aB"),
    Rule { exception: Some('w'), ..forbidden("Md", "Y") },
    forbidden("AN", "HhKkms"),
    forbidden("N", "A"),
    forbidden("A", "N"),
    forbidden("n", "S"),
    forbidden("S", "n"),
    forbidden("B", "a"),
    forbidden("a", "B"),
    forbidden("y", "u"),
    forbidden("u", "y"),
];

const fn forbidden(triggers: &'static str, letters: &'static str) -> Rule {
    Rule { triggers, letters, is_required: false, exception: None }
}

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    for method in class.methods_with_code() {
        // By program counter, with that of the next instruction.
        let mut found: JavaHashMap<i32, (usize, BugInstance)> = JavaHashMap::new();
        let mut last = None;
        let mut scan = method.stack_scan();
        while let Some(at) = scan.next()? {
            let pc = at.instruction.pc;
            match at.opcode() {
                op::PUTSTATIC | op::PUTFIELD => {
                    let previous = last.and_then(|last| found.remove(&last).map(|bug| (last, bug)));
                    let Some((last, (next_pc, mut bug))) = previous else { continue };
                    if next_pc == pc {
                        let field = class.class.constants.member(at.instruction.index())?;
                        let is_static = at.opcode() == op::PUTSTATIC;
                        let field = class.referenced_field(field, is_static);
                        bug.annotations.push(BugAnnotation::Field(field));
                    }
                    found.insert(last, (next_pc, bug));
                }
                op::INVOKEVIRTUAL..=op::INVOKEINTERFACE => {
                    if let Some(bug) = check_call(&method, &at, &scan.stack)? {
                        found.insert(at.pc(), (at.instruction.next_pc(), bug));
                        last = Some(at.pc());
                    }
                }
                _ => {}
            }
        }
        for (_, (_, bug)) in found.iter() {
            bugs.report(bug.clone());
        }
    }
    Ok(())
}

fn check_call(
    method: &MethodContext,
    at: &At,
    stack: &OpcodeStack,
) -> Result<Option<BugInstance>> {
    let called = method.class.class.constants.member(at.instruction.index())?;
    let Some(position) = format_position(called).filter(|_| stack.depth() > 0) else {
        return Ok(None);
    };
    let format = match &stack.item(position).borrow().constant {
        Some(Constant::String(format)) => format.clone(),
        _ => return Ok(None),
    };
    let letters: String = format.split('\'').step_by(2).collect();
    if !RULES.iter().any(|rule| rule.is_broken_by(&letters)) {
        return Ok(None);
    }
    let mut bug = method.bug("FS_BAD_DATE_FORMAT_FLAG_COMBO", NORMAL_PRIORITY);
    bug.annotations.push(method.called_method(at, stack)?);
    bug.annotations.push(BugAnnotation::string_with_role(&format, StringAnnotation::FORMAT_ROLE));
    let line = method.source_line_at(at.instruction.pc);
    bug.annotations.push(BugAnnotation::SourceLine(line));
    Ok(Some(bug))
}

/// Where the format is on the stack when a formatter is made from it.
fn format_position(called: MemberRef) -> Option<usize> {
    const FAST: &str = "org/apache/commons/lang3/time/FastDateFormat";
    let (arguments, returned) = called.descriptor.split_once(')')?;
    let is_maker = match (called.class, returned) {
        ("java/text/SimpleDateFormat", "V") => match called.name {
            "<init>" => true,
            "applyPattern" | "applyLocalizedPattern" => arguments == "(Ljava/lang/String;",
            _ => false,
        },
        ("java/time/format/DateTimeFormatter", "Ljava/time/format/DateTimeFormatter;") => {
            called.name == "ofPattern"
        }
        (FAST, "Lorg/apache/commons/lang3/time/FastDateFormat;") => called.name == "getInstance",
        _ => false,
    };
    let second = arguments.strip_prefix("(Ljava/lang/String;").filter(|_| is_maker)?;
    match second {
        "" => Some(0),
        "Ljava/util/Locale;" => Some(1),
        "Ljava/text/DateFormatSymbols;" if returned == "V" => Some(1),
        "Ljava/util/TimeZone;" if called.class == FAST => Some(1),
        _ => None,
    }
}

impl Rule {
    fn is_broken_by(&self, format: &str) -> bool {
        let has_any = |letters: &str| format.contains(|c| letters.contains(c));
        !self.exception.is_some_and(|letter| format.contains(letter))
            && has_any(self.triggers)
            && has_any(self.letters) != self.is_required
    }
}
