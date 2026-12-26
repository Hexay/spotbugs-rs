//! Calls of methods and what they throw.

use std::rc::Rc;

use super::classes::{is_platform_class, Class, Method, ACC_ABSTRACT, THROWABLE};
use super::execute::Frame;
use super::natives;
use super::stop::{Run, Stop};
use super::value::{Object, Payload, Value};
use super::{Active, Machine};
use crate::classfile::descriptor::argument_count;
use crate::classfile::instructions::Instruction;
use crate::classfile::op::{INVOKESPECIAL, INVOKESTATIC};
use crate::classfile::{Attribute, MemberRef};

const ACC_PRIVATE: u16 = 0x0002;

impl Machine<'_, '_> {
    /// `invokevirtual`, `invokespecial`, `invokestatic` and `invokeinterface`
    pub(super) fn call(&mut self, instruction: &Instruction, frame: &mut Frame) -> Run<()> {
        let member = frame.file.constants.member(instruction.index())?;
        let is_static = instruction.opcode == INVOKESTATIC;
        let count = argument_count(member.descriptor) + usize::from(!is_static);
        let args = frame.pop_many(count)?;
        let returned = match instruction.opcode {
            INVOKESTATIC => self.call_static(member, args),
            INVOKESPECIAL => {
                args[0].object()?;
                let class = self.load(member.class)?;
                self.invoke(&find(&class, member)?, args)
            }
            _ => self.call_virtual(member, args),
        }?;
        frame.stack.extend(returned);
        Ok(())
    }

    pub(super) fn call_static(&mut self, member: MemberRef, args: Vec<Value>) -> Run<Option<Value>> {
        let class = self.load(member.class)?;
        let method = find(&class, member)?;
        // Such classes are not initialized, because that takes more than the interpreter has.
        if !natives::has(&method) {
            self.initialize(&method.class)?;
        }
        self.invoke(&method, args)
    }

    /// The first argument decides about the method.
    pub(super) fn call_virtual(
        &mut self,
        member: MemberRef,
        args: Vec<Value>,
    ) -> Run<Option<Value>> {
        let receiver = args[0].object()?.clone();
        if let Payload::Proxy { class, value } = &receiver.payload {
            return self.ask_annotation(class, value.as_ref(), member);
        }
        if let Payload::Opaque(text) = &receiver.payload {
            if member.name == "toString" {
                return self.new_text(text).map(|text| Some(Value::Ref(text)));
            }
            // TODO: call the other methods of BCEL's `ObjectType`, which stands for a class.
            return Err(Stop::unsupported(format!("{} of {}", member.name, receiver.class.name)));
        }
        let declared = find(&self.load(member.class)?, member)?;
        let method = match declared.has(ACC_PRIVATE) {
            true => declared,
            false => find(&receiver.class, member)?,
        };
        if let Payload::Lambda(lambda) = &receiver.payload {
            if method.has(ACC_ABSTRACT) && lambda.method == member.name {
                return self.call_lambda(lambda, member.descriptor, args);
            }
        }
        self.invoke(&method, args)
    }

    /// Calls a method that the interpreter itself needs.
    pub(super) fn call_method(
        &mut self,
        class: &str,
        name: &str,
        descriptor: &str,
        args: Vec<Value>,
    ) -> Run<Value> {
        let returned = self.call_virtual(MemberRef { class, name, descriptor }, args)?;
        returned.ok_or_else(|| Stop::unsupported("nothing is returned"))
    }

    pub(super) fn construct(
        &mut self,
        class: &str,
        descriptor: &str,
        mut args: Vec<Value>,
    ) -> Run<Rc<Object>> {
        let class = self.load(class)?;
        let object = self.allocate(&class)?;
        args.insert(0, Value::Ref(object.clone()));
        let member = MemberRef { class: &class.name, name: "<init>", descriptor };
        let constructor = class.own_method(member.name, descriptor);
        let constructor = constructor.ok_or_else(|| Stop::unsupported("no such constructor"))?;
        self.invoke(&constructor, args)?;
        Ok(object)
    }

    /// Makes the object of an exception that an instruction raised.
    pub(super) fn as_thrown(&mut self, stop: Stop) -> Stop {
        let Stop::Raised { class, message } = stop else { return stop };
        let made = match message {
            None => self.construct(class, "()V", Vec::new()),
            Some(message) => self.new_text(&message).and_then(|message| {
                self.construct(class, "(Ljava/lang/String;)V", vec![Value::Ref(message)])
            }),
        };
        made.map_or_else(|stop| stop, Stop::Thrown)
    }

    /// `Throwable.fillInStackTrace`: the frames below those that make the exception.
    pub(super) fn trace(&self, exception: &Object) -> Vec<String> {
        let makes_exception = |active: &&Active| {
            let method = &active.method;
            let name = &method.member().name;
            let is_filling = name == "fillInStackTrace" && method.class.name == THROWABLE;
            is_filling || name == "<init>" && exception.class.is_subtype(&method.class.name)
        };
        let frames = self.active.iter().rev().skip_while(makes_exception);
        frames.map(Active::describe).collect()
    }
}

impl Active {
    /// `StackTraceElement.toString`
    fn describe(&self) -> String {
        let file = &self.method.file;
        let source = file.attributes.iter().find_map(|attribute| match attribute {
            Attribute::SourceFile(name) => Some(name.as_str()),
            _ => None,
        });
        let place = match (source, self.line()) {
            (Some(source), Some(line)) => format!("{source}:{line}"),
            (Some(source), None) => source.to_owned(),
            (None, _) => "Unknown Source".to_owned(),
        };
        let class = &self.method.class.name;
        let module = if is_platform_class(class) { "java.base/" } else { "" };
        format!("{module}{}.{}({place})", class.replace('/', "."), self.method.member().name)
    }

    fn line(&self) -> Option<u16> {
        let code = self.method.member().attributes.iter().find_map(|attribute| match attribute {
            Attribute::Code(code) => Some(code),
            _ => None,
        })?;
        let tables = code.attributes.iter().filter_map(|attribute| match attribute {
            Attribute::LineNumbers(lines) => Some(lines),
            _ => None,
        });
        let before = tables.flatten().filter(|(start, _)| usize::from(*start) <= self.pc);
        before.max_by_key(|(start, _)| *start).map(|(_, line)| *line)
    }
}

pub(super) fn find(class: &Rc<Class>, member: MemberRef) -> Run<Method> {
    let method = match member.name {
        "<init>" => class.own_method(member.name, member.descriptor),
        _ => class.find_method(member.name, member.descriptor),
    };
    method.ok_or_else(|| {
        Stop::unsupported(format!("no method {}.{}{}", class.name, member.name, member.descriptor))
    })
}
