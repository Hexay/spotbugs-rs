//! Port of `WrongMapIterator`: iterating over the keys of a map to look up each value.

use super::context::ClassContext;
use super::method_context::MethodContext;
use crate::bugs::{BugAccumulator, BugAnnotation, BugReporter, NORMAL_PRIORITY};
use crate::classfile::instructions::{op, Instruction, Instructions};
use crate::classfile::reader::Result;
use crate::classfile::MemberRef;
use crate::dataflow;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Loaded<'a> {
    Nothing,
    Local(u16),
    /// Of the class or of `this`, and whether it is static.
    Field(MemberRef<'a>, bool),
}

/// Where a value is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Place {
    Nowhere,
    Stack,
    Register(u16),
}

struct Progress<'a> {
    loaded: Loaded<'a>,
    map: Loaded<'a>,
    key_set: Place,
    iterator: Place,
    key: Place,
    is_ready: bool,
}

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    let mut mentioned = class.class.constants.members();
    if !mentioned.any(|called| is_key_set(called)) {
        return Ok(());
    }
    for method in class.methods_with_code() {
        let mut found = BugAccumulator::default();
        let mut progress = Progress::new();
        for instruction in Instructions::new(&method.code.bytecode) {
            let instruction = instruction?;
            if let Some(map) = progress.advance(&method, &instruction)? {
                let kind = "WMI_WRONG_MAP_ITERATOR";
                let mut bug = class.bug_in_method(kind, NORMAL_PRIORITY, method.method);
                if let Loaded::Field(field, is_static) = map {
                    let field = class.referenced_field(field, is_static);
                    bug.annotations.push(BugAnnotation::Field(field));
                }
                found.add(bug, method.accumulated_line_at(instruction.pc), bugs);
            }
        }
        found.report(bugs);
    }
    Ok(())
}

fn is_key_set(called: MemberRef) -> bool {
    (called.name, called.descriptor) == ("keySet", "()Ljava/util/Set;")
}

impl Place {
    fn after_store(self, register: u16) -> Self {
        match self {
            Self::Register(current) if current == register => Self::Nowhere,
            Self::Stack => Self::Register(register),
            unchanged => unchanged,
        }
    }

    fn leave_stack(&mut self) {
        if *self == Self::Stack {
            *self = Self::Nowhere;
        }
    }
}

impl<'a> Progress<'a> {
    fn new() -> Self {
        Self {
            loaded: Loaded::Nothing,
            map: Loaded::Nothing,
            key_set: Place::Nowhere,
            iterator: Place::Nowhere,
            key: Place::Nowhere,
            is_ready: false,
        }
    }

    /// Returns the map if the instruction looks up a key in it.
    fn advance(
        &mut self,
        method: &MethodContext<'a>,
        instruction: &Instruction,
    ) -> Result<Option<Loaded<'a>>> {
        let constants = &method.class.class.constants;
        let mut found = None;
        match instruction.opcode {
            _ if instruction.is_store() && !instruction.is_load() => {
                let register = instruction.register().unwrap_or_default();
                for place in [&mut self.key_set, &mut self.iterator, &mut self.key] {
                    *place = place.after_store(register);
                }
            }
            op::INVOKEINTERFACE | op::INVOKEVIRTUAL => {
                let called = constants.member(instruction.index())?;
                found = self.call(method, called, instruction.pc);
            }
            op::INVOKESTATIC => {
                self.leave_stack(true);
                let called = constants.member(instruction.index())?;
                if called.name == "valueOf" && is_box(called.class) {
                    return Ok(None);
                }
            }
            op::CHECKCAST => self.leave_stack(false),
            _ => self.leave_stack(true),
        }
        let is_map_loaded = self.loaded != Loaded::Nothing && self.loaded == self.map;
        self.loaded = match instruction.opcode {
            _ if instruction.is_load() && !instruction.is_store() => {
                Loaded::Local(instruction.register().unwrap_or_default())
            }
            op::GETSTATIC => Loaded::Field(constants.member(instruction.index())?, true),
            op::GETFIELD if self.loaded == Loaded::Local(0) => {
                Loaded::Field(constants.member(instruction.index())?, false)
            }
            _ => Loaded::Nothing,
        };
        self.is_ready = is_map_loaded && self.is_loaded(self.key);
        Ok(found)
    }

    fn call(&mut self, method: &MethodContext, called: MemberRef, pc: usize) -> Option<Loaded<'a>> {
        let is_at_hand = |place| place == Place::Stack || self.is_loaded(place);
        if self.loaded != Loaded::Nothing && is_key_set(called) && is_map(method, called.class) {
            if is_enum_map(method, pc).unwrap_or(false) {
                return None;
            }
            self.map = self.loaded;
            self.leave_stack(true);
            self.key_set = Place::Stack;
        } else if is_at_hand(self.key_set)
            && (called.name, called.descriptor) == ("iterator", "()Ljava/util/Iterator;")
        {
            self.leave_stack(true);
            self.iterator = Place::Stack;
        } else if is_at_hand(self.iterator)
            && (called.name, called.descriptor) == ("next", "()Ljava/lang/Object;")
        {
            self.leave_stack(true);
            self.key = Place::Stack;
        } else if self.is_ready
            && (called.name, called.descriptor)
                == ("get", "(Ljava/lang/Object;)Ljava/lang/Object;")
        {
            let map = self.map;
            *self = Self::new();
            return Some(map);
        } else {
            let is_unboxing = matches!(
                (called.name, called.class),
                ("intValue", "java/lang/Integer")
                    | ("longValue", "java/lang/Long")
                    | ("doubleValue", "java/lang/Double")
                    | ("floatValue", "java/lang/Float")
            );
            self.leave_stack(!is_unboxing);
        }
        None
    }

    fn is_loaded(&self, place: Place) -> bool {
        matches!((self.loaded, place), (Loaded::Local(a), Place::Register(b)) if a == b)
    }

    fn leave_stack(&mut self, includes_key: bool) {
        self.key_set.leave_stack();
        self.iterator.leave_stack();
        if includes_key {
            self.key.leave_stack();
        }
    }
}

fn is_box(class: &str) -> bool {
    matches!(class, "java/lang/Integer" | "java/lang/Long" | "java/lang/Double" | "java/lang/Float")
}

/// `implementsMap`, which looks at the interfaces of each superclass but not at their parents.
fn is_map(method: &MethodContext, class: &str) -> bool {
    let mut next = Some(class.to_owned());
    while let Some(name) = next {
        match name.as_str() {
            "java/util/EnumMap" => return false,
            "java/util/Map" => return true,
            _ => {}
        }
        let Ok(class) = method.class.shared.classes.get(&name) else { return false };
        if class.interfaces.iter().any(|interface| interface == "java/util/Map") {
            return true;
        }
        next = class.superclass.clone();
    }
    false
}

/// Whether the type analysis knows that the object at a call is an `EnumMap`.
fn is_enum_map(method: &MethodContext, pc: usize) -> dataflow::Result<bool> {
    let analyses = method.analyses()?;
    let cfg = &analyses.cfg;
    let types = analyses.types()?;
    let locations = cfg.locations().filter(|at| cfg.code.position(at.handle) == pc as i32);
    let mut frames = locations.filter_map(|at| types.at(at).ok());
    let Some(frame) = frames.find(|frame| frame.is_valid()) else { return Ok(false) };
    Ok(frame.peek()?.kind.descriptor() == "Ljava/util/EnumMap;")
}
