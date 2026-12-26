//! Runs bytecode of the analyzed program, for the validators of type qualifiers. The JDK that the
//! program is analyzed with supplies the classes of the library, whose bytecode runs too.
//!
//! Nothing here can read files, start threads or run native code: native methods that are not
//! listed in `natives` end the run with `Stop::Unsupported`.

mod annotation;
mod arithmetic;
mod boxes;
mod calls;
mod classes;
mod dynamic;
mod execute;
mod formats;
mod loading;
mod memory;
mod mirrors;
mod natives;
mod searching;
mod stop;
mod value;

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use crate::analysis::Classes;
use crate::classfile::annotations::ElementValue;
use crate::classfile::{parse, ClassFile, MemberRef};
use crate::classpath::{Jar, JSR305};
use classes::{Class, Method};
pub use stop::{Run, Stop};
pub use value::{Object, Value};
use value::Payload;

/// For one call from outside. The original would seem to hang.
const MAX_STEPS: usize = 10_000_000;

/// What the program has done so far.
pub struct State {
    loaded: HashMap<String, Rc<Class>>,
    /// Of `Integer.TYPE` and the like.
    primitives: HashMap<String, Rc<Class>>,
    literals: HashMap<Vec<u16>, Rc<Object>>,
    annotations: Annotations,
    /// The annotation classes that have a proxy class.
    proxies: Vec<String>,
    last_hash: i32,
}

/// The annotations of JSR 305 that SpotBugs brings with it.
struct Annotations(Option<Jar>);

pub struct Machine<'s, 'c> {
    state: &'s mut State,
    classes: &'s Classes<'c>,
    active: Vec<Active>,
    steps: usize,
}

/// A method that runs, and where it is.
struct Active {
    method: Method,
    pc: usize,
}

impl Annotations {
    fn class(&mut self, name: &str) -> Option<Rc<ClassFile>> {
        let data = self.0.as_mut()?.read(&format!("{name}.class")).ok()??;
        parse(&data).ok().map(Rc::new)
    }
}

impl State {
    pub fn new() -> Self {
        Self {
            loaded: HashMap::new(),
            primitives: HashMap::new(),
            literals: HashMap::new(),
            annotations: Annotations(Jar::from_bytes(JSR305).ok()),
            proxies: Vec::new(),
            last_hash: 0,
        }
    }
}

impl<'s, 'c> Machine<'s, 'c> {
    pub fn new(state: &'s mut State, classes: &'s Classes<'c>) -> Self {
        Self { state, classes, active: Vec::new(), steps: 0 }
    }

    pub fn is_exhausted(&self) -> bool {
        self.steps > MAX_STEPS
    }

    fn count_step(&mut self) -> Run<()> {
        self.steps += 1;
        if self.is_exhausted() { Err(Stop::unsupported("too many steps")) } else { Ok(()) }
    }

    pub fn find_class(&mut self, name: &str) -> Run<Rc<Class>> {
        self.load(name)
    }

    /// Calls the constructor without parameters.
    pub fn instantiate(&mut self, class: &str) -> Run<Rc<Object>> {
        self.construct(class, "()V", Vec::new())
    }

    /// An annotation that only knows its `value`.
    pub fn annotation(&mut self, class: &str, value: Option<ElementValue>) -> Run<Rc<Object>> {
        let loaded = self.load(class)?;
        self.proxy_name(&loaded);
        let proxy = self.made_up("proxy", &[class])?;
        let class = class.to_owned();
        Ok(self.new_object(&proxy, Payload::Proxy { class, value }))
    }

    /// Calls an instance method, whose object is the first argument.
    pub fn call_method_of(&mut self, member: MemberRef, args: Vec<Value>) -> Run<Option<Value>> {
        self.call_virtual(member, args)
    }

    pub fn string(&mut self, text: &str) -> Run<Value> {
        self.new_text(text).map(Value::Ref)
    }

    /// The primitive value in the box that `valueOf` returns.
    pub fn number(&mut self, descriptor: &str, value: Value) -> Run<Value> {
        self.boxed(descriptor, value)
    }

    /// An object of a class of SpotBugs, of which only `toString` can be called.
    pub fn opaque(&mut self, class: &str, text: String) -> Run<Value> {
        let class = self.made_up(class, &[])?;
        Ok(Value::Ref(self.new_object(&class, Payload::Opaque(text))))
    }

    /// `toString()`
    pub fn describe(&mut self, object: &Rc<Object>) -> Run<String> {
        let units = self.text_of(object)?.ok_or_else(Stop::null_pointer)?;
        Ok(String::from_utf16_lossy(&units))
    }
}

impl Object {
    pub fn is_instance(&self, class: &str) -> bool {
        self.class.is_subtype(class)
    }

    /// `Enum.name`
    pub fn enum_name(&self) -> Run<String> {
        boxes::string(self.field("java/lang/Enum", "name")?.object()?)
    }

    /// Of a `Throwable`: its frames, innermost first.
    pub fn stack_trace(&self) -> Vec<String> {
        match &self.payload {
            Payload::Trace(trace) => RefCell::borrow(trace).clone(),
            _ => Vec::new(),
        }
    }
}
