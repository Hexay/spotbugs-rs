//! The annotation that a validator gets: `Proxy` with the handler of `TypeQualifierValue`.

use std::rc::Rc;

use super::boxes::box_class;
use super::classes::{Class, Method, OBJECT};
use super::stop::{Run, Stop};
use super::value::Value;
use super::Machine;
use crate::classfile::annotations::ElementValue;
use crate::classfile::descriptor::{argument_types, return_type};
use crate::classfile::{Attribute, Constant, MemberRef};

const ACC_PUBLIC: u16 = 0x0001;
const HANDLER: &str =
    "edu.umd.cs.findbugs.ba.jsr305.TypeQualifierValue.lambda$new$0(TypeQualifierValue.java:163)";
/// How many proxy classes there are in the original before the first qualifier with a validator.
// TODO: this may depend on the options and plugins.
const OTHER_PROXIES: usize = 18;

impl Machine<'_, '_> {
    /// Calls a method of the annotation of the class with this name.
    pub(super) fn ask_annotation(
        &mut self,
        name: &str,
        value: Option<&ElementValue>,
        member: MemberRef,
    ) -> Run<Option<Value>> {
        let class = self.load(name)?;
        if member.name == "getClass" {
            return Err(Stop::unsupported("the class of a proxy"));
        }
        let proxy = self.proxy_name(&class);
        let frame = format!("{proxy}.{}(Unknown Source)", member.name);
        if member.name == "value" {
            return self.answer(value, return_type(member.descriptor), frame).map(Some);
        }
        let object = self.load(OBJECT)?;
        let method = object.own_method(member.name, member.descriptor);
        let method = method.or_else(|| class.find_method(member.name, member.descriptor));
        let method = method.ok_or_else(|| Stop::unsupported("no such element"))?;
        let message = format!("Can't handle {}", describe(&method));
        let class = "java/lang/UnsupportedOperationException";
        Err(self.thrown_by(Stop::raised(class, message), vec![HANDLER.to_owned(), frame]))
    }

    /// Makes the exception, whose first frames are not of interpreted methods.
    fn thrown_by(&mut self, stop: Stop, frames: Vec<String>) -> Stop {
        let stop = self.as_thrown(stop);
        if let Stop::Thrown(exception) = &stop {
            if let super::value::Payload::Trace(trace) = &exception.payload {
                trace.borrow_mut().splice(0..0, frames);
            }
        }
        stop
    }

    /// The `value` as ASM read it, which must be what the method returns.
    fn answer(&mut self, value: Option<&ElementValue>, wanted: &str, frame: String) -> Run<Value> {
        let is_reference = wanted.starts_with(['L', '[']);
        let (tag, value) = match value {
            None if is_reference => return Ok(Value::Null),
            None => return Err(self.thrown_by(Stop::null_pointer(), vec![frame])),
            Some(ElementValue::Constant { tag, value }) => (char::from(*tag).to_string(), value),
            // TODO: these are no values of the wanted type, so that the original throws a
            // ClassCastException, with the random number of a class loader for enums.
            Some(_) => return Err(Stop::unsupported("an element that is no constant")),
        };
        let value = match value {
            Constant::Utf8(text) => {
                let text = self.new_text(text)?;
                let class = wanted.strip_prefix('L').and_then(|name| name.strip_suffix(';'));
                self.check_cast(&text, class.unwrap_or(wanted))?;
                return Ok(Value::Ref(text));
            }
            Constant::Integer(value) => Value::Int(*value),
            Constant::Long(value) => Value::Long(*value),
            Constant::Float(value) => Value::Float(*value),
            Constant::Double(value) => Value::Double(*value),
            _ => return Err(Stop::unsupported("an unknown element")),
        };
        if box_class(wanted).is_none() || wanted != tag {
            return Err(Stop::unsupported("an element of another type"));
        }
        Ok(value)
    }

    /// Classes get their numbers in the order in which they are made.
    pub(super) fn proxy_name(&mut self, class: &Rc<Class>) -> String {
        let proxies = &mut self.state.proxies;
        let known = proxies.iter().position(|name| *name == class.name);
        let index = known.unwrap_or_else(|| {
            proxies.push(class.name.clone());
            proxies.len() - 1
        });
        let is_public = class.file.as_ref().is_some_and(|file| file.access & ACC_PUBLIC != 0);
        let package = match class.name.rsplit_once('/') {
            _ if is_public => "com.sun.proxy.".to_owned(),
            Some((package, _)) => format!("{}.", package.replace('/', ".")),
            None => String::new(),
        };
        format!("{package}$Proxy{}", OTHER_PROXIES + index)
    }
}

/// `Method.toString`
fn describe(method: &Method) -> String {
    const MODIFIERS: [(u16, &str); 9] = [
        (0x0001, "public"), (0x0004, "protected"), (0x0002, "private"), (0x0400, "abstract"),
        (0x0008, "static"), (0x0010, "final"), (0x0020, "synchronized"), (0x0100, "native"),
        (0x0800, "strictfp"),
    ];
    let member = method.member();
    let mut text = String::new();
    for (_, name) in MODIFIERS.iter().filter(|(access, _)| method.has(*access)) {
        text += &format!("{name} ");
    }
    let arguments: Vec<String> = argument_types(&member.descriptor).map(type_name).collect();
    let class = method.class.name.replace('/', ".");
    let returned = type_name(return_type(&member.descriptor));
    text += &format!("{returned} {class}.{}({})", member.name, arguments.join(","));
    for attribute in &member.attributes {
        if let Attribute::Exceptions(names) = attribute {
            text += &format!(" throws {}", names.join(",").replace('/', "."));
        }
    }
    text
}

/// `Class.getTypeName`
fn type_name(descriptor: &str) -> String {
    let element = descriptor.trim_start_matches('[');
    let dimensions = "[]".repeat(descriptor.len() - element.len());
    let primitive = super::mirrors::PRIMITIVES.iter().find(|(kind, _)| *kind == element);
    let name = primitive.map_or_else(
        || element.trim_start_matches('L').trim_end_matches(';').replace('/', "."),
        |(_, name)| (*name).to_owned(),
    );
    name + &dimensions
}
