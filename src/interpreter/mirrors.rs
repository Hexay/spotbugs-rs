//! The methods of `java.lang.Class`.

use std::rc::Rc;

use super::classes::{component, Class};
use super::natives::Native;
use super::stop::{Run, Stop};
use super::value::{Payload, Value};
use super::Machine;
use crate::classfile::{Attribute, MemberRef};

pub(super) const PRIMITIVES: [(&str, &str); 9] = [
    ("Z", "boolean"), ("B", "byte"), ("C", "char"), ("S", "short"), ("I", "int"), ("J", "long"),
    ("F", "float"), ("D", "double"), ("V", "void"),
];

/// Slashed, an array descriptor, or the name of a primitive type.
pub(super) fn name(mirror: &Value) -> Run<String> {
    match &mirror.object()?.payload {
        Payload::Mirror(name) => Ok(name.clone()),
        _ => Err(Stop::unsupported("a class is expected")),
    }
}

pub(super) fn find(method: &str, descriptor: &str) -> Option<Native> {
    let native: Native = match method {
        "initClassName" => |machine, args| {
            let name = name(&args[0])?.replace('/', ".");
            machine.literal(&name).map(Some)
        },
        "getSimpleName" => |machine, args| {
            let class = class_of(machine, &args[0])?;
            let name = simple_name(machine, &class)?;
            machine.literal(&name).map(Some)
        },
        "desiredAssertionStatus" => |_, _| Ok(Some(Value::boolean(false))),
        "getPrimitiveClass" => |machine, args| {
            let name = super::boxes::string(args[0].object()?)?;
            primitive(machine, &name).map(Some)
        },
        "isInstance" => |machine, args| {
            let name = name(&args[0])?;
            let object = args[1].reference()?;
            Ok(Some(Value::boolean(object.is_some_and(|o| machine.is_instance(o, &name)))))
        },
        "isInterface" => |machine, args| {
            let class = class_of(machine, &args[0])?;
            Ok(Some(Value::boolean(class.is_interface())))
        },
        "isArray" => |_, args| Ok(Some(Value::boolean(name(&args[0])?.starts_with('[')))),
        "isPrimitive" => |_, args| Ok(Some(Value::boolean(is_primitive(&name(&args[0])?)))),
        "getSuperclass" => |machine, args| {
            let class = class_of(machine, &args[0])?;
            match class.superclass.as_ref().filter(|_| !class.is_interface()) {
                Some(superclass) => machine.mirror(superclass).map(Some),
                None => Ok(Some(Value::Null)),
            }
        },
        "getComponentType" => |machine, args| {
            let name = name(&args[0])?;
            if !name.starts_with('[') {
                return Ok(Some(Value::Null));
            }
            let descriptor = &name[1..];
            if let Some((_, primitive_name)) = PRIMITIVES.iter().find(|(d, _)| *d == descriptor) {
                return primitive(machine, primitive_name).map(Some);
            }
            let class = machine.load(component(&name))?;
            machine.mirror(&class).map(Some)
        },
        "getEnumConstantsShared" => |machine, args| {
            let class = class_of(machine, &args[0])?;
            if !class.is_enum() {
                return Ok(Some(Value::Null));
            }
            let descriptor = format!("()[L{};", class.name);
            let values =
                MemberRef { class: &class.name, name: "values", descriptor: &descriptor };
            machine.call_static(values, Vec::new())
        },
        "cast" if descriptor.starts_with("(Ljava/lang/Object;)") => |machine, args| {
            let class = name(&args[0])?;
            match args[1].reference()? {
                // The message differs from that of a cast in the code.
                Some(object) if !machine.is_instance(object, &class) => {
                    let (class, from) = (class.replace('/', "."), &object.class.name);
                    let message = format!("Cannot cast {} to {class}", from.replace('/', "."));
                    Err(Stop::raised("java/lang/ClassCastException", message))
                }
                _ => Ok(Some(args[1].clone())),
            }
        },
        _ => return None,
    };
    Some(native)
}

fn is_primitive(name: &str) -> bool {
    PRIMITIVES.iter().any(|(_, primitive)| *primitive == name)
}

fn class_of(machine: &mut Machine, mirror: &Value) -> Run<Rc<Class>> {
    let name = name(mirror)?;
    if is_primitive(&name) {
        return Err(Stop::unsupported("a question about a primitive type"));
    }
    machine.load(&name)
}

fn primitive(machine: &mut Machine, name: &str) -> Run<Value> {
    let class = match machine.state.primitives.get(name) {
        Some(class) => class.clone(),
        None => {
            let class = machine.made_up(name, &[])?;
            machine.state.primitives.insert(name.to_owned(), class.clone());
            class
        }
    };
    machine.mirror(&class)
}

/// `Class.getSimpleName`
fn simple_name(machine: &mut Machine, class: &Rc<Class>) -> Run<String> {
    if class.name.starts_with('[') {
        let descriptor = &class.name[1..];
        let primitive = PRIMITIVES.iter().find(|(kind, _)| *kind == descriptor);
        let element = match primitive {
            Some((_, name)) => (*name).to_owned(),
            None => {
                let element = machine.load(component(&class.name))?;
                simple_name(machine, &element)?
            }
        };
        return Ok(format!("{element}[]"));
    }
    let attributes = class.file.iter().flat_map(|file| &file.attributes);
    let mut inner_classes = attributes.flat_map(|attribute| match attribute {
        Attribute::InnerClasses(classes) => classes.as_slice(),
        _ => &[],
    });
    Ok(match inner_classes.find(|inner| inner.inner == class.name) {
        Some(inner) => inner.name.clone().unwrap_or_default(),
        None => class.name.rsplit('/').next().unwrap_or_default().to_owned(),
    })
}
