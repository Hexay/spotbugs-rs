//! Port of `ReadReturnShouldBeChecked`: calls to `read` or `skip` that ignore how much was read.

use super::context::ClassContext;
use super::method_context::MethodContext;
use crate::analysis::Classes;
use crate::bugs::{
    BugAccumulator, BugAnnotation, BugReporter, HIGH_PRIORITY, LOW_PRIORITY, NORMAL_PRIORITY,
};
use crate::classfile::instructions::op;
use crate::classfile::reader::Result;
use crate::classfile::MemberRef;
use crate::stack::{At, Constant, ItemRef, OpcodeStack, StackScan};

/// How many instructions a call that tells the available size counts for.
const AVAILABLE_RANGE: i32 = 70;

enum Call {
    Read,
    SizeOrSkip,
    /// Any other instruction.
    Other,
}

#[derive(Default)]
struct Calls<'a> {
    last: Option<MemberRef<'a>>,
    /// The last call of `read` or `skip`.
    location: usize,
    was_read: bool,
    was_skip: bool,
    knows_size: bool,
    is_buffered: bool,
    /// Runs out after `AVAILABLE_RANGE` instructions.
    size_known_for: i32,
    result: Option<ItemRef>,
}

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    for method in class.methods_with_code() {
        let mut found = BugAccumulator::default();
        let mut calls = Calls::default();
        let mut scan = method.stack_scan();
        while let Some(at) = scan.next()? {
            match calls.see_call(class, &at)? {
                Call::Read => {
                    calls.remember_result(&mut scan);
                    continue;
                }
                Call::SizeOrSkip => continue,
                Call::Other => {}
            }
            let bug = match at.opcode() {
                op::POP | op::POP2 => calls.ignored(),
                op::FCMPL..=op::DCMPG | op::LCMP | op::IF_ICMPEQ..=op::IF_ICMPLE => {
                    calls.compared_with_minus_one(&scan.stack)
                }
                _ => None,
            };
            if let Some((kind, priority)) = bug {
                report(&method, &calls, kind, priority, &mut found, bugs);
            }
            if at.opcode() == op::DUP {
                calls.result = None;
            }
            if calls.was_read && matches!(at.opcode(), op::I2F | op::I2D | op::I2L) {
                calls.remember_result(&mut scan);
            }
            calls.was_read = false;
            calls.was_skip = false;
        }
        found.report(bugs);
    }
    Ok(())
}

fn report(
    method: &MethodContext,
    calls: &Calls,
    kind: &str,
    priority: i32,
    found: &mut BugAccumulator,
    bugs: &mut BugReporter,
) {
    let mut bug = method.bug(kind, priority);
    let called = calls.last.map(|called| method.class.called_method(called, false));
    bug.annotations.extend(called.map(BugAnnotation::Method));
    found.add(bug, method.source_line_at(calls.location), bugs);
}

impl<'a> Calls<'a> {
    fn see_call(&mut self, class: &ClassContext<'a>, at: &At) -> Result<Call> {
        let is_call = matches!(at.opcode(), op::INVOKEVIRTUAL | op::INVOKEINTERFACE);
        if is_call {
            self.last = Some(class.class.constants.member(at.instruction.index())?);
        }
        let called = self.last.filter(|_| is_call);
        if called.is_some_and(tells_size) {
            self.size_known_for = AVAILABLE_RANGE;
            return Ok(Call::SizeOrSkip);
        }
        self.size_known_for = self.size_known_for.wrapping_sub(1);
        let Some(called) = called else { return Ok(Call::Other) };
        let classes = &class.shared.classes;
        let is_read = called.name == "read"
            && matches!(called.descriptor, "([B)I" | "([BII)I" | "([C)I" | "([CII)I");
        let is_skip = matches!(
            (called.name, called.descriptor),
            ("skip", "(J)J") | ("skipBytes", "(I)I")
        );
        if !(is_read || is_skip) || !is_input_stream(called.class, classes) {
            return Ok(Call::Other);
        }
        const IMAGE_STREAM: &str = "javax/imageio/stream/ImageInputStream";
        if is_skip && classes.implements(called.class, IMAGE_STREAM) == Ok(true) {
            return Ok(Call::Other);
        }
        self.location = at.instruction.pc;
        self.knows_size = self.size_known_for > 0;
        if is_read {
            self.was_read = true;
            return Ok(Call::Read);
        }
        self.was_skip = true;
        self.is_buffered = is_buffered(called.class, classes);
        self.knows_size &= !self.is_buffered;
        Ok(Call::SizeOrSkip)
    }

    fn remember_result(&mut self, scan: &mut StackScan) {
        scan.finish_instruction();
        self.result = (scan.stack.depth() > 0).then(|| scan.stack.item(0));
    }

    fn ignored(&self) -> Option<(&'static str, i32)> {
        if self.was_read {
            Some(("RR_NOT_CHECKED", self.priority()))
        } else if self.was_skip {
            let priority = if self.is_buffered { HIGH_PRIORITY } else { self.priority() };
            Some(("SR_NOT_CHECKED", priority))
        } else {
            None
        }
    }

    fn priority(&self) -> i32 {
        if self.knows_size { LOW_PRIORITY } else { NORMAL_PRIORITY }
    }

    fn compared_with_minus_one(&self, stack: &OpcodeStack) -> Option<(&'static str, i32)> {
        let result = self.result.as_ref().filter(|_| stack.depth() > 1)?;
        let (right, left) = (stack.item(0), stack.item(1));
        let other = if *left.borrow() == *result.borrow() {
            right
        } else if *right.borrow() == *result.borrow() {
            left
        } else {
            return None;
        };
        let is_minus_one = match other.borrow().constant {
            Some(Constant::Int(value)) => value == -1,
            Some(Constant::Long(value)) => value == -1,
            Some(Constant::Float(value)) => value == -1.0,
            Some(Constant::Double(value)) => value == -1.0,
            _ => false,
        };
        is_minus_one.then(|| ("NCR_NOT_PROPERLY_CHECKED_READ", self.priority()))
    }
}

fn tells_size(called: MemberRef) -> bool {
    let is_int = called.descriptor == "()I";
    called.name == "available" && is_int
        || called.name.starts_with("get") && called.name.ends_with("Length") && is_int
        || called.class == "java/io/File" && called.name == "length" && called.descriptor == "()J"
}

fn is_input_stream(class: &str, classes: &Classes) -> bool {
    !class.starts_with('[')
        && ["java/io/InputStream", "java/io/DataInput", "java/io/Reader"]
            .iter()
            .any(|stream| classes.is_subtype(class, stream))
        && !classes.is_subtype(class, "java/io/ByteArrayInputStream")
}

fn is_buffered(class: &str, classes: &Classes) -> bool {
    const BUFFERED: &str = "java/io/BufferedInputStream";
    let superclasses = classes.get(class).and_then(|class| classes.superclasses(&class));
    superclasses.is_ok_and(|all| class == BUFFERED || all.iter().any(|c| c.name == BUFFERED))
}
