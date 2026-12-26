//! Port of `TypeAnalysis`: the types of local variables and of the words of the stack.

mod calls;
mod generic_maps;
mod model;
mod narrowing;
mod targets;
mod thrown;
mod traced;

use std::cell::RefCell;
use std::rc::Rc;

use super::{
    merge_types, transfer_instructions, Analysis, Dataflow, Frame, Knowledge, Result, ValueNumber,
    ValueNumbering,
};
use crate::cfg::{BlockId, Cfg, Direction, EdgeId, EdgeKey, Handle, Location};
use crate::classfile::descriptor::argument_types;
use crate::classfile::{Attribute, Code, LocalVariable, Member};
use crate::fast_hash::FastMap;
use crate::types::{generic_parameters, ExceptionSet, ExceptionTypes, Primitive, Type};
pub use model::type_of_field;
use model::Checks;
pub use generic_maps::has_parameters_of_map;
pub use traced::WRAPPERS;

#[derive(Debug, Clone)]
pub struct Typed {
    pub kind: Type,
    /// It is not an object of a subclass.
    pub is_exact: bool,
}

pub type TypeFrame = Frame<Typed>;

/// A value that was compared with a type, or with null.
#[derive(Debug, Clone)]
struct Checked {
    value: ValueNumber,
    kind: Type,
}

pub struct TypeFrames<'a> {
    cfg: Rc<Cfg>,
    /// Not used with minimal effort.
    numbers: Option<Rc<Dataflow<ValueNumbering<'a>>>>,
    exceptions: Rc<ExceptionTypes>,
    knowledge: Knowledge<'a>,
    entry: TypeFrame,
    generic_locals: Vec<LocalVariable>,
    state: RefCell<State>,
    trace: Option<traced::Trace>,
}

#[derive(Default)]
struct State {
    checks: Checks,
    /// By the block that ends with a branch on the check.
    checked: FastMap<BlockId, Option<Checked>>,
    /// Of several equal edges only the last one counts, as in the original.
    thrown: FastMap<EdgeKey, ExceptionSet>,
    /// Types that come from type parameters.
    generic: Vec<Type>,
}

impl<'a> TypeFrames<'a> {
    pub fn new(
        cfg: Rc<Cfg>,
        method: &Member,
        numbers: Option<Rc<Dataflow<ValueNumbering<'a>>>>,
        exceptions: Rc<ExceptionTypes>,
        knowledge: Knowledge<'a>,
    ) -> Self {
        Self {
            entry: Frame::with_locals(entry_types(&cfg, method)),
            generic_locals: method.code().map(generic_locals).unwrap_or_default(),
            state: RefCell::default(),
            trace: None,
            cfg,
            numbers,
            exceptions,
            knowledge,
        }
    }

    /// What is thrown over an exception edge.
    pub fn thrown_on(&self, edge: EdgeId) -> ExceptionSet {
        let known = self.state.borrow().thrown.get(&self.cfg.edge(edge).key()).cloned();
        known.unwrap_or_else(|| ExceptionSet::new(&self.exceptions))
    }

    /// `isImpliedByGenericTypes`, which goes by identity: a cast gives a new type.
    pub fn is_implied_by_generics(&self, kind: &Type) -> bool {
        self.state.borrow().generic.iter().any(|known| match (known, kind) {
            (Type::Generic(a), Type::Generic(b)) => Rc::ptr_eq(a, b),
            (Type::Exception(a), Type::Exception(b)) => Rc::ptr_eq(a, b),
            (Type::Object(a), Type::Object(b)) => Rc::ptr_eq(a, b),
            (Type::Array(a, _), Type::Array(b, _)) => Rc::ptr_eq(a, b),
            _ => false,
        })
    }

    fn remember_generic(&self, kind: &Type) {
        if !self.is_implied_by_generics(kind) {
            self.state.borrow_mut().generic.push(kind.clone());
        }
    }

    fn stack_number(&self, at: Location, depth: usize) -> Option<ValueNumber> {
        let frame = self.numbers.as_ref()?.at(at).ok()?.frame;
        frame.stack_value(depth).ok().copied()
    }

    /// The class that a value on the stack is the `Class` object of.
    fn class_of_object(&self, at: Location, depth: usize) -> Option<String> {
        let value = self.stack_number(at, depth)?;
        let numbers = &self.numbers.as_ref()?.analysis;
        value
            .has_flag(ValueNumber::CLASS_OBJECT)
            .then(|| numbers.with_numbers(|all| all.class_name(value).map(str::to_owned)))
            .flatten()
    }

    /// What the handler gets that an edge goes to.
    fn caught_on(&self, edge: EdgeId) -> Type {
        let classes = self.knowledge.classes;
        let thrown = Some(self.thrown_on(edge)).filter(|_| self.knowledge.effort.is_accurate());
        let common = |a: &Type, b: &Type| classes.first_common_superclass(a, b).map(Some);
        let known = thrown
            .filter(|set| !set.is_empty())
            .and_then(|set| classes.problems.check_anywhere(set.into_type(common)));
        let target = self.cfg.block(self.cfg.edge(edge).target);
        known.or_else(|| target.catches.clone().flatten()).unwrap_or_else(Type::throwable)
    }
}

fn entry_types(cfg: &Cfg, method: &Member) -> Vec<Typed> {
    let arguments: Vec<&str> = argument_types(&method.descriptor).collect();
    let signature = method.source_signature().and_then(|s| generic_parameters(s).ok());
    let signature = signature.filter(|generic| generic.len() == arguments.len());
    let mut kinds = Vec::new();
    if !cfg.is_static() {
        kinds.push(Type::of_class(&cfg.code.class));
    }
    for (i, argument) in arguments.iter().enumerate() {
        let kind = Type::from_descriptor(argument);
        // The second word comes first here, unlike on the stack.
        match kind {
            Type::Primitive(Primitive::Long) => kinds.push(Type::LongExtra),
            Type::Primitive(Primitive::Double) => kinds.push(Type::DoubleExtra),
            _ => {}
        }
        let generic = signature.as_ref().filter(|_| kind.is_reference());
        let generic = generic.and_then(|signature| Type::from_generic(signature[i]).ok().flatten());
        kinds.push(generic.unwrap_or(kind));
    }
    kinds.resize(cfg.code.max_locals, Type::Bottom);
    kinds.into_iter().map(|kind| Typed { kind, is_exact: false }).collect()
}

/// The local variables with type parameters. Only the last table counts.
fn generic_locals(code: &Code) -> Vec<LocalVariable> {
    let tables = code.attributes.iter().rev();
    let table = tables.filter_map(|attribute| match attribute {
        Attribute::LocalVariableTypes(variables) => Some(variables),
        _ => None,
    });
    let mut variables = table.take(1).flatten().cloned().collect::<Vec<_>>();
    variables.retain(|variable| variable.descriptor.contains('<'));
    variables
}

impl Analysis for TypeFrames<'_> {
    type Fact = TypeFrame;

    fn cfg(&self) -> &Rc<Cfg> {
        &self.cfg
    }

    fn direction(&self) -> Direction {
        Direction::Forward
    }

    fn top(&self) -> TypeFrame {
        Frame::top(self.cfg.code.max_locals)
    }

    fn entry_fact(&self) -> Result<TypeFrame> {
        Ok(self.entry.clone())
    }

    fn is_top(&self, fact: &TypeFrame) -> bool {
        fact.is_top()
    }

    fn is_valid(&self, fact: &TypeFrame) -> bool {
        fact.is_valid()
    }

    fn is_same(&self, a: &TypeFrame, b: &TypeFrame) -> bool {
        a.is_same(b, |a, b| a.kind.java_equals(&b.kind))
    }

    fn transfer(
        &self,
        block: BlockId,
        end: Option<Handle>,
        start: &TypeFrame,
    ) -> Result<TypeFrame> {
        self.state.borrow_mut().checks.checked = None;
        let fact = transfer_instructions(self, block, end, start)?;
        self.update_thrown(block, start)?;
        let state = &mut *self.state.borrow_mut();
        state.checked.remove(&block);
        // Can be left over from another block, but then nothing is checked.
        if state.checks.is_followed_by_branch {
            state.checked.insert(block, state.checks.checked.clone());
        }
        Ok(fact)
    }

    fn transfer_instruction(&self, at: Location, fact: &mut TypeFrame) -> Result<()> {
        let mut checks = std::mem::take(&mut self.state.borrow_mut().checks);
        let result = self.run(at, fact, &mut checks);
        self.state.borrow_mut().checks = checks;
        result
    }

    fn meet(&self, fact: TypeFrame, edge: EdgeId, result: &mut TypeFrame, _: bool) -> Result<()> {
        let mut changed = fact.clone();
        if fact.is_valid() {
            if self.cfg.block(self.cfg.edge(edge).target).is_handler() {
                changed.clear_stack();
                changed.push(Typed { kind: self.caught_on(edge), is_exact: false });
            }
            self.narrow(edge, &fact, &mut changed);
        }
        if !result.starts_merge(&changed) {
            return Ok(());
        }
        for (mine, theirs) in result.slots_mut().iter_mut().zip(changed.slots()) {
            let merged =
                merge_types(&mine.kind, &theirs.kind, self.knowledge.classes, &self.exceptions);
            mine.is_exact &= theirs.is_exact && theirs.kind.java_equals(&mine.kind);
            mine.kind = merged;
        }
        Ok(())
    }

    fn describe(&self, fact: &TypeFrame) -> String {
        fact.describe(" | ", |_, value| {
            let mark = if value.is_exact { "!" } else { "" };
            format!("{mark}{},", value.kind.to_java_string())
        })
    }
}
