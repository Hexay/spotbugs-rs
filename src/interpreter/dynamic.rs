//! `invokedynamic`: string concatenation, lambdas and method references.

use super::boxes::box_class;
use super::execute::Frame;
use super::stop::{Run, Stop};
use super::value::{Handle, Lambda, Payload, Value};
use super::Machine;
use crate::classfile::descriptor::{argument_types, return_type};
use crate::classfile::instructions::Instruction;
use crate::classfile::{Attribute, ClassFile, Constant, MemberRef};
use crate::java::{double_to_string, float_to_string};

const CONCATENATION: &str = "java/lang/invoke/StringConcatFactory";
const LAMBDAS: &str = "java/lang/invoke/LambdaMetafactory";
const REF_INVOKE_STATIC: u8 = 6;
const REF_NEW_INVOKE_SPECIAL: u8 = 8;

impl Machine<'_, '_> {
    pub(super) fn call_dynamic(&mut self, instruction: &Instruction, frame: &mut Frame) -> Run<()> {
        let file = frame.file;
        let (name, descriptor) = file.constants.call_site(instruction.index())?;
        let Constant::InvokeDynamic { bootstrap, .. } = file.constants.get(instruction.index())?
        else {
            return Err(Stop::unsupported("a broken call site"));
        };
        let table = file.attributes.iter().find_map(|attribute| match attribute {
            Attribute::BootstrapMethods(methods) => methods.get(usize::from(*bootstrap)),
            _ => None,
        });
        let (factory, constants) = table.ok_or_else(|| Stop::unsupported("no bootstrap method"))?;
        let factory = handle(file, *factory)?;
        let args = frame.pop_many(argument_types(descriptor).count())?;
        let value = match (factory.class.as_str(), factory.name.as_str()) {
            (CONCATENATION, "makeConcatWithConstants") => {
                self.concatenate(file, descriptor, constants, args)?
            }
            (CONCATENATION, "makeConcat") => {
                let mut text = Vec::new();
                for (kind, arg) in argument_types(descriptor).zip(args) {
                    self.append(&mut text, kind, arg)?;
                }
                Value::Ref(self.new_string(&text)?)
            }
            (LAMBDAS, "metafactory" | "altMetafactory") => {
                let implementation = constants.get(1).copied().unwrap_or_default();
                let implementation = handle(file, implementation)?;
                let interface = return_type(descriptor);
                let interface = interface.trim_start_matches('L').trim_end_matches(';');
                let mut interfaces = vec![interface];
                interfaces.extend(more_interfaces(file, constants)?);
                let class = self.made_up("lambda", &interfaces)?;
                let method = name.to_owned();
                let lambda = Lambda { method, implementation, captured: args };
                Value::Ref(self.new_object(&class, Payload::Lambda(lambda)))
            }
            (class, name) => return Err(Stop::unsupported(format!("{class}.{name}"))),
        };
        frame.stack.push(value);
        Ok(())
    }

    /// The recipe has a mark for each argument and each constant.
    fn concatenate(
        &mut self,
        file: &ClassFile,
        descriptor: &str,
        constants: &[u16],
        args: Vec<Value>,
    ) -> Run<Value> {
        const ARGUMENT: u16 = 1;
        const CONSTANT: u16 = 2;
        let (recipe, constants) =
            constants.split_first().ok_or_else(|| Stop::unsupported("no recipe"))?;
        let mut constants = constants.iter();
        let mut args = argument_types(descriptor).zip(args);
        let mut text = Vec::new();
        for unit in constant_text(file, *recipe)?.encode_utf16() {
            match unit {
                ARGUMENT => {
                    let arg = args.next();
                    let (kind, arg) = arg.ok_or_else(|| Stop::unsupported("a broken recipe"))?;
                    self.append(&mut text, kind, arg)?;
                }
                CONSTANT => {
                    let constant = constants.next().copied().unwrap_or_default();
                    text.extend(constant_text(file, constant)?.encode_utf16());
                }
                _ => text.push(unit),
            }
        }
        Ok(Value::Ref(self.new_string(&text)?))
    }

    /// `String.valueOf`
    fn append(&mut self, text: &mut Vec<u16>, kind: &str, value: Value) -> Run<()> {
        let described = match (kind, value) {
            ("Z", Value::Int(value)) => (value != 0).to_string(),
            ("C", Value::Int(value)) => {
                text.push(value as u16);
                return Ok(());
            }
            (_, Value::Int(value)) => value.to_string(),
            (_, Value::Long(value)) => value.to_string(),
            (_, Value::Float(value)) => float_to_string(value),
            (_, Value::Double(value)) => double_to_string(value),
            (_, Value::Null) => "null".to_owned(),
            (_, Value::Ref(object)) => match self.text_of(&object)? {
                Some(units) => {
                    text.extend(units);
                    return Ok(());
                }
                None => "null".to_owned(),
            },
        };
        text.extend(described.encode_utf16());
        Ok(())
    }

    /// `args` starts with the lambda itself.
    pub(super) fn call_lambda(
        &mut self,
        lambda: &Lambda,
        descriptor: &str,
        args: Vec<Value>,
    ) -> Run<Option<Value>> {
        let Handle { kind, class, name, descriptor: own } = &lambda.implementation;
        let has_receiver = !matches!(*kind, REF_INVOKE_STATIC | REF_NEW_INVOKE_SPECIAL);
        let given = lambda.captured.iter().cloned().chain(args.into_iter().skip(1));
        let mut args = given.collect::<Vec<_>>();
        for (kind, arg) in argument_types(own).zip(args.iter_mut().skip(has_receiver.into())) {
            *arg = self.adapt(kind, std::mem::replace(arg, Value::Null))?;
        }
        let member = MemberRef { class, name, descriptor: own };
        let returned = match *kind {
            REF_INVOKE_STATIC => self.call_static(member, args)?,
            REF_NEW_INVOKE_SPECIAL => return Ok(Some(Value::Ref(self.construct(class, own, args)?))),
            _ => self.call_virtual(member, args)?,
        };
        match (return_type(descriptor), returned) {
            ("V", _) | (_, None) => Ok(None),
            (wanted, Some(value)) if wanted.starts_with(['L', '[']) => {
                self.boxed(return_type(own), value).map(Some)
            }
            (wanted, Some(value)) => self.adapt(wanted, value).map(Some),
        }
    }

    /// Takes a value out of its box if a primitive type is wanted, or puts it into one.
    fn adapt(&mut self, wanted: &str, value: Value) -> Run<Value> {
        match (&value, wanted.starts_with(['L', '['])) {
            (Value::Ref(_) | Value::Null, true) => Ok(value),
            (Value::Ref(_) | Value::Null, false) => {
                let object = value.object()?;
                if box_class(wanted) != Some(object.class.name.as_str()) {
                    return Err(Stop::unsupported("a conversion of a number"));
                }
                object.field(&object.class.name, "value")
            }
            (_, true) => Err(Stop::unsupported("an argument of a lambda goes into a box")),
            (_, false) => Ok(value),
        }
    }
}

/// What `altMetafactory` adds: flags, then the number of interfaces and these.
fn more_interfaces<'f>(file: &'f ClassFile, constants: &[u16]) -> Run<Vec<&'f str>> {
    const FLAG_SERIALIZABLE: i32 = 1;
    const FLAG_MARKERS: i32 = 2;
    let Some(flags) = constants.get(3) else { return Ok(Vec::new()) };
    let Constant::Integer(flags) = file.constants.get(*flags)? else {
        return Err(Stop::unsupported("a broken lambda"));
    };
    let mut interfaces = Vec::new();
    if flags & FLAG_SERIALIZABLE != 0 {
        interfaces.push("java/io/Serializable");
    }
    if flags & FLAG_MARKERS != 0 {
        let classes = constants.iter().skip(5);
        interfaces.extend(classes.map_while(|index| file.constants.class_name(*index).ok()));
    }
    Ok(interfaces)
}

fn constant_text(file: &ClassFile, index: u16) -> Run<&str> {
    match file.constants.get(index)? {
        Constant::String(text) => Ok(file.constants.utf8(*text)?),
        _ => Err(Stop::unsupported("a constant of a concatenation")),
    }
}

fn handle(file: &ClassFile, index: u16) -> Run<Handle> {
    let Constant::MethodHandle { kind, reference } = file.constants.get(index)? else {
        return Err(Stop::unsupported("no method handle"));
    };
    let member = file.constants.member(*reference)?;
    Ok(Handle {
        kind: *kind,
        class: member.class.to_owned(),
        name: member.name.to_owned(),
        descriptor: member.descriptor.to_owned(),
    })
}
