//! What the instructions of a method do with fields.

use std::rc::Rc;

use super::field_uses::{FieldSet, FieldUses};
use super::reflective_access::Accessor;
use super::{ClassState, UnreadFields};
use crate::analysis::{MemberId, MissingClass, ProgramPoint};
use crate::bugs::{BugAccumulator, BugReporter};
use crate::classfile::instructions::op;
use crate::classfile::reader::Result;
use crate::classfile::{Member, MemberRef};
use crate::detect::context::{ACC_PRIVATE, ACC_STATIC, ACC_SYNCHRONIZED};
use crate::detect::junit_tests::is_test_case;
use crate::detect::method_context::MethodContext;
use crate::stack::{argument_count, At, OpcodeStack};

pub(super) struct MethodVisit<'v, 'a> {
    pub(super) method: &'v MethodContext<'a>,
    pub(super) class: &'v mut ClassState,
    pub(super) uses: &'v mut FieldUses,
    pub(super) all: &'v mut UnreadFields,
    pub(super) bugs: BugAccumulator,
    pub(super) id: Rc<MemberId>,
    /// Read by the last instruction, unless the next one shows that it writes the value back.
    pending_read: Option<Rc<MemberId>>,
    /// How much of `aload_0; aload_0; getfield; putfield` was seen.
    self_assignment: usize,
    null_tested: FieldSet,
    pub(super) reads_static_field: bool,
    pub(super) has_static_call: bool,
    pub(super) has_lock: bool,
    /// Uses of what may be the outer object in a constructor.
    first_argument_uses: usize,
    /// Latest first.
    previous: [u8; 2],
    /// Created last, until it is stored.
    pub(super) accessor: Option<Accessor>,
}

impl<'v, 'a> MethodVisit<'v, 'a> {
    pub fn new(
        method: &'v MethodContext<'a>,
        class: &'v mut ClassState,
        uses: &'v mut FieldUses,
        all: &'v mut UnreadFields,
    ) -> Self {
        let Member { name, descriptor, access, .. } = method.method;
        let id = MemberRef { class: &method.class.class.name, name, descriptor };
        Self {
            id: Rc::new(MemberId::declared(id, access & ACC_STATIC != 0)),
            method,
            class,
            uses,
            all,
            bugs: BugAccumulator::default(),
            pending_read: None,
            self_assignment: 0,
            null_tested: FieldSet::new(),
            reads_static_field: false,
            has_static_call: false,
            has_lock: access & ACC_SYNCHRONIZED != 0,
            first_argument_uses: 0,
            previous: [op::NOP; 2],
            accessor: None,
        }
    }

    pub fn run(mut self, bugs: &mut BugReporter) -> Result<()> {
        let mut scan = self.method.stack_scan();
        while let Some(at) = scan.next()? {
            self.visit(&at, &scan.stack, bugs)?;
            self.previous = [at.opcode(), self.previous[0]];
        }
        let class_name = &self.method.class.class_name;
        if self.is_constructor() && self.first_argument_uses > 1 && class_name.contains(['$', '+']) {
            self.uses.needs_outer_object_in_constructor.insert(class_name.clone());
        }
        self.bugs.report(bugs);
        Ok(())
    }

    fn is_constructor(&self) -> bool {
        self.id.name == "<init>"
    }

    fn visit(&mut self, at: &At, stack: &OpcodeStack, bugs: &mut BugReporter) -> Result<()> {
        let opcode = at.opcode();
        self.has_lock |= opcode == op::MONITORENTER;
        let is_self_assignment = self.finish_read(at);
        self.track_accessors(at, stack)?;
        match opcode {
            op::GETSTATIC => self.reads_static_field = true,
            op::INVOKESTATIC => self.has_static_call = true,
            op::PUTSTATIC if !self.id.is_static => self.check_static_write(at, stack, bugs),
            _ => {}
        }
        self.all.anonymous_classes.note(self.method, at, stack)?;
        if matches!(opcode, op::INVOKEVIRTUAL..=op::INVOKEINTERFACE) {
            self.note_call(at, stack)?;
        }
        self.note_null_tests(opcode, stack);
        self.note_dereference(at, stack)?;
        match opcode {
            op::ALOAD_1 => self.first_argument_uses += 1,
            op::GETFIELD | op::GETSTATIC => self.note_read(at),
            op::PUTFIELD | op::PUTSTATIC if !is_self_assignment => self.note_write(at, stack),
            _ => {}
        }
        Ok(())
    }

    /// Returns whether the instruction writes a value back to the field that it was read from.
    fn finish_read(&mut self, at: &At) -> bool {
        const PATTERN: [u8; 4] = [op::ALOAD_0, op::ALOAD_0, op::GETFIELD, op::PUTFIELD];
        let opcode = at.opcode();
        let matches = PATTERN[self.self_assignment] == opcode;
        let is_complete = matches && self.self_assignment == 3;
        self.self_assignment = if matches && !is_complete { self.self_assignment + 1 } else { 0 };
        let Some(read) = self.pending_read.take() else { return false };
        let is_self_assignment = (is_complete || opcode == op::PUTSTATIC)
            && at.field().is_ok_and(|written| written == read);
        if !is_self_assignment {
            self.uses.read.insert(read);
        }
        is_self_assignment
    }

    fn note_call(&mut self, at: &At, stack: &OpcodeStack) -> Result<()> {
        let called = self.method.member(&at.instruction)?;
        let is_own = called.class == self.method.class.class.name;
        if is_own && matches!(&*self.id.name, "<init>" | "<clinit>") {
            let called = (called.name.to_owned(), called.descriptor.to_owned());
            self.class.called_from_constructors.insert(called);
        }
        let arguments = argument_count(called.descriptor);
        let is_super_call = at.opcode() == op::INVOKESPECIAL && !is_own;
        self.class.has_self_call_in_constructor |= self.is_constructor()
            && !is_super_call
            && stack.depth() > arguments
            && stack.item(arguments).borrow().register == 0;
        Ok(())
    }

    fn note_null_tests(&mut self, opcode: u8, stack: &OpcodeStack) {
        let tested = match opcode {
            op::IFNULL | op::IFNONNULL if stack.depth() > 0 => {
                stack.item(0).borrow().field().cloned()
            }
            op::IF_ACMPEQ | op::IF_ACMPNE if stack.depth() >= 2 => {
                let (top, second) = (stack.item(0), stack.item(1));
                let (top, second) = (top.borrow(), second.borrow());
                let second_field = second.field().filter(|_| top.is_null);
                second_field.or_else(|| top.field().filter(|_| second.is_null)).cloned()
            }
            _ => None,
        };
        self.null_tested.extend(tested.map(Rc::new));
    }

    /// `computePlacesAssumedNonnull`
    fn note_dereference(&mut self, at: &At, stack: &OpcodeStack) -> Result<()> {
        let position = match at.opcode() {
            op::ARRAYLENGTH | op::GETFIELD => 0,
            op::INVOKEVIRTUAL | op::INVOKEINTERFACE | op::INVOKESPECIAL => {
                argument_count(self.method.member(&at.instruction)?.descriptor)
            }
            // The original leaves out arrays of `long`, `float` and `double`.
            op::PUTFIELD | op::IALOAD | op::AALOAD..=op::SALOAD => 1,
            op::IASTORE | op::AASTORE..=op::SASTORE => 2,
            _ => return Ok(()),
        };
        if stack.depth() < position {
            return Ok(());
        }
        let Some(field) = stack.item(position).borrow().field().cloned() else { return Ok(()) };
        if field.is_static
            || self.null_tested.contains(&field)
            || self.uses.is_set_early_to_non_null(&field)
        {
            return Ok(());
        }
        let is_safe = self.method.analyses().and_then(|analyses| {
            let fact = analyses.null_values()?.before_exception_check(at.pc())?;
            Ok(!fact.frame.is_valid() || fact.frame.stack_value(position)?.is_non_null())
        });
        // The original goes on after a failed analysis.
        if !is_safe.unwrap_or(false) {
            let point = ProgramPoint { method: self.id.clone(), pc: at.pc() };
            self.uses.assume_non_null(Rc::new(field), point);
        }
        Ok(())
    }

    fn note_read(&mut self, at: &At) {
        let Ok(field) = at.field() else { return };
        if self.id.name == "readResolve" && at.opcode() == op::GETFIELD {
            self.uses.written.insert(field.clone());
            self.uses.written_non_null.insert(field.clone());
        }
        self.note_access(&field, at);
        self.pending_read = Some(field);
    }

    fn note_access(&mut self, field: &Rc<MemberId>, at: &At) {
        let line = || self.method.source_line_at(at.pc() as usize);
        self.uses.accesses.entry(field.clone()).or_insert_with(line);
    }

    fn note_write(&mut self, at: &At, stack: &OpcodeStack) {
        let Ok(field) = at.field() else { return };
        let item = (stack.depth() > 0).then(|| stack.item(0));
        let is_null = item.as_ref().map(|item| item.borrow().is_null);
        if is_null == Some(false) {
            self.null_tested.insert(field.clone());
        }
        self.uses.written.insert(field.clone());
        let writes_null = match self.previous {
            [op::ACONST_NULL, before] => before != op::GOTO,
            [op::CHECKCAST, op::ACONST_NULL] => is_null == Some(true),
            _ => false,
        };
        if !writes_null {
            self.uses.written_non_null.insert(field.clone());
        }
        if !writes_null && self.uses.read.contains(&field) {
            self.uses.accesses.remove(&field);
        } else {
            self.note_access(&field, at);
        }

        let is_constructor = matches!(&*self.id.name, "<init>" | "<clinit>");
        if self.id.is_static != field.is_static || !is_constructor && !self.is_initializer() {
            self.uses.written_outside_initialization.insert(field);
            return;
        }
        if !writes_null {
            self.uses.assumed_non_null.remove(&field);
        }
        if !is_constructor {
            self.uses.written_in_initialization.insert(field);
            return;
        }
        let is_new = item.is_some_and(|item| item.borrow().is_newly_allocated());
        if field.descriptor == "Ljava/lang/ThreadLocal;" && is_new {
            let point = ProgramPoint { method: self.id.clone(), pc: at.pc() };
            self.uses.thread_locals_set_in_constructor.insert(field.clone(), point);
        }
        self.uses.written_in_constructor.insert(field);
    }

    /// Whether a method other than a constructor counts as part of the initialization.
    fn is_initializer(&self) -> bool {
        const ANNOTATIONS: [&str; 7] = [
            "Ljakarta/annotation/PostConstruct;",
            "Ljavax/annotation/PostConstruct;",
            "Lorg/testng/annotations/BeforeClass;",
            "Lorg/junit/jupiter/api/BeforeAll;",
            "Lorg/junit/jupiter/api/BeforeEach;",
            "Lorg/junit/Before;",
            "Lorg/junit/BeforeClass;",
        ];
        let MemberId { name, descriptor, .. } = &*self.id;
        let class = self.method.class;
        let method = self.method.method;
        let annotations = || class.java_annotations(&method.attributes);
        // Names the direct superclass, whichever is missing.
        let named_superclass =
            |_| class.class.superclass.as_deref().map_or_else(MissingClass::unnamed, MissingClass::new);
        let is_test_case = || {
            let found = is_test_case(class, class.class).map_err(named_superclass);
            class.shared.classes.problems.check_anywhere(found).unwrap_or(false)
        };
        matches!(name.as_str(), "init" | "initialize")
            || self.class.called_from_constructors.contains(&(name.clone(), descriptor.clone()))
            || annotations().iter().any(|a| ANNOTATIONS.contains(&&*a.descriptor))
            || name == "setUp" && is_test_case()
            || method.access & ACC_PRIVATE != 0
    }
}
