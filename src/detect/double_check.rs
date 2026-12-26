//! Port of `FindDoubleCheck`: double-checked locking of a field that is not volatile, or whose
//! object still changes after the assignment.

use std::rc::Rc;

use super::context::ClassContext;
use super::method_context::MethodContext;
use super::null_comparison::normalized_null_test;
use crate::analysis::MemberId;
use crate::bugs::{BugAnnotation, BugReporter, FieldAnnotation, SourceLine, NORMAL_PRIORITY};
use crate::classfile::instructions::op;
use crate::classfile::reader::Result;
use crate::stack::{argument_count, At, OpcodeStack};

const STORED_ROLE: &str = "SOURCE_LINE_STORED";
const LONG_AGO: u32 = 1000;

/// A volatile field that was assigned.
struct Assigned {
    field: Rc<MemberId>,
    pc: usize,
}

enum Stage {
    Start,
    Checked,
    Locked,
    CheckedAgain,
    Assigned(Option<Assigned>),
    Done,
}

struct DoubleCheck {
    stage: Stage,
    /// Instructions since the last progress.
    count: usize,
    start: usize,
    end: usize,
    has_lock: bool,
    checked: Vec<FieldAnnotation>,
    checked_twice: Vec<FieldAnnotation>,
    loaded: Option<FieldAnnotation>,
    since_reference: u32,
    /// Only counts loads of references.
    since_boolean: u32,
}

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    for method in class.methods_with_code() {
        let mut check = DoubleCheck::new();
        let mut scan = method.stack_scan();
        while let Some(at) = scan.next()? {
            check.follow(&method, &at, &scan.stack, bugs)?;
        }
    }
    Ok(())
}

fn contains(fields: &[FieldAnnotation], field: &FieldAnnotation) -> bool {
    fields.iter().any(|known| known.is_same_field(field))
}

impl DoubleCheck {
    fn new() -> Self {
        Self {
            stage: Stage::Start,
            count: 0,
            start: 0,
            end: 0,
            has_lock: false,
            checked: Vec::new(),
            checked_twice: Vec::new(),
            loaded: None,
            since_reference: LONG_AGO,
            since_boolean: LONG_AGO,
        }
    }

    fn follow(
        &mut self,
        method: &MethodContext,
        at: &At,
        stack: &OpcodeStack,
        bugs: &mut BugReporter,
    ) -> Result<()> {
        let opcode = normalized_null_test(at.opcode(), &at.previous);
        self.has_lock |= opcode == op::MONITORENTER;
        self.note_load(method, at)?;
        let check = self.checked_field(opcode).cloned();
        let offset = at.branch_target().map_or(0, |target| target - at.pc());
        match &self.stage {
            Stage::Start => {
                let is_first = !self.has_lock && is_first_check(opcode, offset);
                if let Some(field) = check.filter(|_| is_first) {
                    self.begin(field, at);
                    self.stage = Stage::Checked;
                }
                self.count = 0;
            }
            Stage::Checked if opcode == op::MONITORENTER => {
                self.stage = Stage::Locked;
                self.count = 0;
            }
            Stage::Checked => match check {
                Some(field) => {
                    if offset > 0 && (opcode == op::IFNONNULL || offset < 10) {
                        self.begin(field, at);
                        self.count = 0;
                    }
                }
                None => self.count_up(),
            },
            Stage::Locked => {
                match check.filter(|field| offset >= 0 && contains(&self.checked, field)) {
                    Some(field) => {
                        self.end = at.instruction.pc;
                        self.checked_twice.push(field);
                        self.stage = Stage::CheckedAgain;
                    }
                    None => self.count_up(),
                }
            }
            Stage::CheckedAgain => {
                if matches!(opcode, op::PUTFIELD | op::PUTSTATIC) {
                    self.follow_store(method, at, bugs)?;
                }
            }
            Stage::Assigned(Some(assigned)) => {
                if opcode == op::MONITOREXIT {
                    self.stage = Stage::Done;
                } else if changes_field_value(method, at, stack, &assigned.field)? {
                    report_change(method, at, assigned, bugs);
                    self.stage = Stage::Done;
                }
            }
            Stage::Assigned(None) | Stage::Done => {}
        }
        Ok(())
    }

    fn note_load(&mut self, method: &MethodContext, at: &At) -> Result<()> {
        if !matches!(at.opcode(), op::GETFIELD | op::GETSTATIC) {
            self.since_reference += 1;
            return Ok(());
        }
        let field = method.member(&at.instruction)?;
        self.loaded = Some(method.class.referenced_field(field, at.opcode() == op::GETSTATIC));
        if field.descriptor == "Z" {
            self.since_boolean = 0;
            self.since_reference += 1;
        } else if field.descriptor.starts_with(['L', '[']) {
            self.since_boolean += 1;
            self.since_reference = 0;
        }
        Ok(())
    }

    /// The field that a conditional jump seems to test.
    fn checked_field(&self, opcode: u8) -> Option<&FieldAnnotation> {
        let is_check = match opcode {
            op::IFNULL | op::IFNONNULL => self.since_reference < 5,
            op::IFEQ | op::IFNE => self.since_boolean < 5,
            _ => false,
        };
        self.loaded.as_ref().filter(|_| is_check)
    }

    fn begin(&mut self, field: FieldAnnotation, at: &At) {
        self.checked.push(field);
        self.start = at.instruction.pc;
    }

    fn count_up(&mut self) {
        self.count += 1;
        if self.count > 10 {
            self.stage = Stage::Start;
        }
    }

    fn follow_store(
        &mut self,
        method: &MethodContext,
        at: &At,
        bugs: &mut BugReporter,
    ) -> Result<()> {
        let member = method.member(&at.instruction)?;
        let field = method.class.referenced_field(member, at.opcode() == op::PUTSTATIC);
        if !contains(&self.checked_twice, &field)
            || member.name.starts_with("class$")
            || member.descriptor == "Ljava/lang/String;"
        {
            return Ok(());
        }
        let declared = method.found_field(&at.instruction)?.filter(|field| field.is_volatile());
        let assigned = match declared {
            Some(field) => {
                let field = Some(field).filter(|field| field.is_reference());
                field.map(|field| Assigned { field: field.id, pc: at.instruction.pc })
            }
            None => {
                let mut bug = method.bug("DC_DOUBLECHECK", NORMAL_PRIORITY);
                let role = FieldAnnotation::ON_ROLE;
                let lines = method.source_lines_between(self.start, self.end);
                bug.annotations.extend([
                    BugAnnotation::Field(FieldAnnotation { role, ..field }),
                    BugAnnotation::SourceLine(lines),
                ]);
                bugs.report(bug);
                None
            }
        };
        self.stage = Stage::Assigned(assigned);
        Ok(())
    }
}

fn is_first_check(opcode: u8, offset: i32) -> bool {
    match opcode {
        op::IFNULL => (1..=9).contains(&offset),
        op::IFEQ | op::IFNE => offset > 0 && !(10..34).contains(&offset),
        _ => offset > 0,
    }
}

/// Whether an instruction changes the object in a field, or passes it to something that may.
fn changes_field_value(
    method: &MethodContext,
    at: &At,
    stack: &OpcodeStack,
    field: &MemberId,
) -> Result<bool> {
    let depth = match at.opcode() {
        op::INVOKEVIRTUAL | op::INVOKESPECIAL | op::INVOKEINTERFACE => {
            let called = method.member(&at.instruction)?;
            if method.class.shared.effects.keeps_fields(&MemberId::declared(called, false)) {
                return Ok(false);
            }
            argument_count(called.descriptor)
        }
        op::PUTFIELD => 1,
        op::IASTORE..=op::SASTORE => 2,
        _ => return Ok(false),
    };
    Ok(stack.item(depth).borrow().field() == Some(field))
}

fn report_change(method: &MethodContext, at: &At, assigned: &Assigned, bugs: &mut BugReporter) {
    let mut bug = method.bug("DC_PARTIALLY_CONSTRUCTED", NORMAL_PRIORITY);
    let field = method.class.referenced_field((*assigned.field).as_ref(), assigned.field.is_static);
    let stored = SourceLine { role: STORED_ROLE, ..method.source_line_at(assigned.pc) };
    bug.annotations.push(BugAnnotation::Field(FieldAnnotation {
        role: FieldAnnotation::ON_ROLE,
        ..field
    }));
    method.add_line(at.instruction.pc, &mut bug);
    bug.annotations.push(BugAnnotation::SourceLine(stored));
    bugs.report(bug);
}
