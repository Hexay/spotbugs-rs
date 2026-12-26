//! Objects, arrays and fields.

use std::cell::RefCell;
use std::rc::Rc;

use super::classes::{
    array_of, component, is_platform_class, Class, ACC_ABSTRACT, OBJECT, THROWABLE,
};
use super::execute::Frame;
use super::natives::is_supported;
use super::stop::{Run, Stop};
use super::value::{Object, Payload, Value};
use super::Machine;
use crate::classfile::instructions::Instruction;
use crate::classfile::op::*;

const PATTERN: &str = "java/util/regex/Pattern";
const LOCALE: &str = "java/util/Locale";
/// Longer arrays would take too much memory.
const MAX_LENGTH: i32 = 1 << 20;

impl Machine<'_, '_> {
    pub(super) fn new_object(&mut self, class: &Rc<Class>, payload: Payload) -> Rc<Object> {
        // Random in the original.
        self.state.last_hash += 1;
        let fields = class.layout.iter().map(|descriptor| Value::default_of(descriptor)).collect();
        Rc::new(Object {
            class: class.clone(),
            hash: self.state.last_hash,
            fields: RefCell::new(fields),
            payload,
        })
    }

    pub(super) fn allocate(&mut self, class: &Rc<Class>) -> Run<Rc<Object>> {
        self.initialize(class)?;
        if class.file.as_ref().is_none_or(|file| file.access & ACC_ABSTRACT != 0) {
            return Err(Stop::unsupported(format!("an object of {}", class.name)));
        }
        let payload = match class.name.as_str() {
            PATTERN => Payload::Compiled(RefCell::default()),
            _ if class.is_subtype(THROWABLE) => Payload::Trace(RefCell::default()),
            _ => Payload::None,
        };
        Ok(self.new_object(class, payload))
    }

    pub(super) fn new_array(&mut self, class: &str, elements: Vec<Value>) -> Run<Value> {
        let class = self.load(class)?;
        Ok(Value::Ref(self.new_object(&class, Payload::Array(RefCell::new(elements)))))
    }

    pub(super) fn empty_array(&mut self, class: &str, length: i32) -> Run<Value> {
        if length < 0 {
            let class = "java/lang/NegativeArraySizeException";
            return Err(Stop::raised(class, length.to_string()));
        }
        if length > MAX_LENGTH {
            return Err(Stop::unsupported("a long array"));
        }
        // Limits the memory too.
        self.steps += length as usize;
        let zero = Value::default_of(class.strip_prefix('[').unwrap_or(class));
        self.new_array(class, vec![zero; length as usize])
    }

    fn many_arrays(&mut self, class: &str, lengths: &[i32]) -> Run<Value> {
        let array = self.empty_array(class, lengths[0])?;
        if lengths.len() > 1 {
            let element_class = class.strip_prefix('[').unwrap_or(class);
            for index in 0..lengths[0] {
                let element = self.many_arrays(element_class, &lengths[1..])?;
                array.object()?.elements()?.borrow_mut()[index as usize] = element;
            }
        }
        Ok(array)
    }

    pub(super) fn load_element(&mut self, array: &Value, index: i32) -> Run<Value> {
        let elements = array.object()?.elements()?.borrow();
        let value = usize::try_from(index).ok().and_then(|index| elements.get(index));
        value.cloned().ok_or_else(|| out_of_bounds(index, elements.len()))
    }

    pub(super) fn store_element(&mut self, array: &Value, index: i32, value: Value) -> Run<()> {
        let array = array.object()?;
        let value = match (array.class.name.as_str(), value) {
            ("[Z", Value::Int(value)) => Value::Int(value & 1),
            ("[B", Value::Int(value)) => Value::Int((value as i8).into()),
            ("[C", Value::Int(value)) => Value::Int((value as u16).into()),
            ("[S", Value::Int(value)) => Value::Int((value as i16).into()),
            (_, value) => value,
        };
        let length = array.elements()?.borrow().len();
        let place = usize::try_from(index).ok().filter(|index| *index < length);
        let place = place.ok_or_else(|| out_of_bounds(index, length))?;
        if let Value::Ref(object) = &value {
            if !self.is_instance(object, component(&array.class.name)) {
                let message = object.class.name.replace('/', ".");
                return Err(Stop::raised("java/lang/ArrayStoreException", message));
            }
        }
        array.elements()?.borrow_mut()[place] = value;
        Ok(())
    }

    pub(super) fn access_field(&mut self, instruction: &Instruction, frame: &mut Frame) -> Run<()> {
        let member = frame.file.constants.member(instruction.index())?;
        let is_static = matches!(instruction.opcode, GETSTATIC | PUTSTATIC);
        let is_store = matches!(instruction.opcode, PUTFIELD | PUTSTATIC);
        let value = if is_store { Some(narrow(member.descriptor, frame.pop()?)) } else { None };
        let class = self.load(member.class)?;
        let owner = class.declaring(member.name, is_static);
        let owner = owner.ok_or_else(|| Stop::unsupported(format!("no field {}", member.name)))?;
        if !is_static {
            let object = frame.pop()?;
            let object = object.object()?;
            match value {
                Some(value) => object.set_field(&owner.name, member.name, value)?,
                None => frame.stack.push(object.field(&owner.name, member.name)?),
            }
            return Ok(());
        }
        if owner.name == LOCALE && matches!(member.name, "ROOT" | "ENGLISH" | "US") && !is_store {
            // These have the same rules for case; nothing else of them is supported.
            let locale = self.new_object(&owner, Payload::None);
            frame.stack.push(Value::Ref(locale));
            return Ok(());
        }
        self.initialize(&owner)?;
        let slot = owner.static_slot(member.name).unwrap_or_default();
        match value {
            Some(value) => owner.statics.borrow_mut()[slot] = value,
            None => frame.stack.push(owner.statics.borrow()[slot].clone()),
        }
        Ok(())
    }

    /// Instructions about objects and arrays as a whole.
    pub(super) fn access_object(
        &mut self,
        instruction: &Instruction,
        frame: &mut Frame,
    ) -> Run<()> {
        const PRIMITIVES: [&str; 8] = ["[Z", "[C", "[F", "[D", "[B", "[S", "[I", "[J"];
        const FIRST_PRIMITIVE: u8 = 4;
        let class_name = || frame.file.constants.class_name(instruction.index());
        let value = match instruction.opcode {
            NEW => {
                let class = self.load(class_name()?)?;
                Value::Ref(self.allocate(&class)?)
            }
            NEWARRAY => {
                let kind = usize::from(instruction.operands[0].wrapping_sub(FIRST_PRIMITIVE));
                let class = PRIMITIVES.get(kind).ok_or_else(|| Stop::unsupported("an array"))?;
                self.empty_array(class, frame.pop()?.int()?)?
            }
            ANEWARRAY => {
                let class = array_of(class_name()?);
                self.empty_array(&class, frame.pop()?.int()?)?
            }
            MULTIANEWARRAY => {
                let class = class_name()?.to_owned();
                let lengths = frame.pop_many(instruction.operands[2].into())?;
                let lengths = lengths.iter().map(Value::int).collect::<Run<Vec<_>>>()?;
                self.many_arrays(&class, &lengths)?
            }
            ARRAYLENGTH => {
                Value::Int(frame.pop()?.object()?.elements()?.borrow().len() as i32)
            }
            CHECKCAST => {
                let class = class_name()?.to_owned();
                let value = frame.pop()?;
                if let Some(object) = value.reference()? {
                    self.check_cast(object, &class)?;
                }
                value
            }
            INSTANCEOF => {
                let class = class_name()?.to_owned();
                let object = frame.pop()?;
                let is_instance = object.reference()?.is_some_and(|o| self.is_instance(o, &class));
                Value::boolean(is_instance)
            }
            opcode => return Err(Stop::unsupported(name(opcode))),
        };
        frame.stack.push(value);
        Ok(())
    }

    pub(super) fn check_cast(&mut self, object: &Object, class: &str) -> Run<()> {
        if self.is_instance(object, class) {
            return Ok(());
        }
        let from = &object.class.name;
        let (dotted_from, dotted_to) = (from.replace('/', "."), class.replace('/', "."));
        let start = format!("class {dotted_from} cannot be cast to class {dotted_to}");
        let of_platform = "in module java.base of loader 'bootstrap'";
        let is_of_platform = |class: &str| {
            let element = component(class.trim_start_matches('['));
            is_platform_class(element.trim_start_matches('L')) || element.len() == 1
        };
        if !is_of_platform(from) || !is_of_platform(class) {
            // TODO: name the class loaders, for which the original has random numbers.
            return Err(Stop::raised("java/lang/ClassCastException", start));
        }
        let message = format!("{start} ({dotted_from} and {dotted_to} are {of_platform})");
        Err(Stop::raised("java/lang/ClassCastException", message))
    }

    /// `Object.clone`
    pub(super) fn copy(&mut self, object: &Object) -> Run<Rc<Object>> {
        let payload = match &object.payload {
            Payload::Array(elements) => Payload::Array(elements.clone()),
            Payload::None if object.class.is_subtype("java/lang/Cloneable") => Payload::None,
            _ => {
                let message = object.class.name.replace('/', ".");
                return Err(Stop::raised("java/lang/CloneNotSupportedException", message));
            }
        };
        let copy = self.new_object(&object.class, payload);
        copy.fields.borrow_mut().clone_from(&object.fields.borrow());
        Ok(copy)
    }

    /// The object of a class or primitive type.
    pub(super) fn mirror(&mut self, class: &Rc<Class>) -> Run<Value> {
        if let Some(mirror) = class.mirror.get() {
            return Ok(Value::Ref(mirror.clone()));
        }
        let class_of_classes = self.load("java/lang/Class")?;
        let mirror = self.new_object(&class_of_classes, Payload::Mirror(class.name.clone()));
        Ok(Value::Ref(class.mirror.get_or_init(|| mirror).clone()))
    }

    /// Stops at classes of the JDK whose state differs from that in a real JVM.
    pub(super) fn check_supported(&self, class: &Class) -> Run<()> {
        if is_platform_class(&class.name) && class.name != OBJECT && !is_supported(&class.name) {
            return Err(Stop::unsupported(class.name.clone()));
        }
        Ok(())
    }
}

fn out_of_bounds(index: i32, length: usize) -> Stop {
    let message = format!("Index {index} out of bounds for length {length}");
    Stop::raised("java/lang/ArrayIndexOutOfBoundsException", message)
}

/// Fields of the small types only keep some bits.
fn narrow(descriptor: &str, value: Value) -> Value {
    match (descriptor, value) {
        ("Z", Value::Int(value)) => Value::Int(value & 1),
        ("B", Value::Int(value)) => Value::Int((value as i8).into()),
        ("C", Value::Int(value)) => Value::Int((value as u16).into()),
        ("S", Value::Int(value)) => Value::Int((value as i16).into()),
        (_, value) => value,
    }
}
