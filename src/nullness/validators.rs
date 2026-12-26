//! The part of `TypeQualifierValue` that runs the `TypeQualifierValidator`s of the analyzed
//! program, which decide whether constants have a type qualifier.

use std::rc::Rc;

use super::validation_frames::{frames_of_construction, frames_of_validation, ConstantSource};
use super::When;
use crate::analysis::Classes;
use crate::cfg::Loadable;
use crate::classfile::annotations::ElementValue;
use crate::classfile::{ClassFile, MemberRef};
use crate::interpreter::{Machine, Object, Run, State, Stop, Value};
use crate::java::{double_to_string, float_to_string, JavaException};

const VALIDATOR: &str = "javax/annotation/meta/TypeQualifierValidator";
const ACC_PUBLIC: u16 = 0x0001;
const ACC_PRIVATE: u16 = 0x0002;
const ACC_PROTECTED: u16 = 0x0004;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ValidatorId(usize);

struct Validator {
    /// The annotation class.
    qualifier: String,
    /// The checker and the annotation, unless the interpreter cannot make them or run them.
    instance: Option<[Rc<Object>; 2]>,
}

pub struct Validators {
    state: State,
    all: Vec<Validator>,
}

impl Validators {
    pub fn new() -> Self {
        Self { state: State::new(), all: Vec::new() }
    }

    /// Looks for the class `Checker` in the qualifier and makes an object of it.
    pub fn construct(
        &mut self,
        classes: &Classes,
        qualifier: &str,
        value: Option<ElementValue>,
    ) -> Option<ValidatorId> {
        let checker = format!("{qualifier}$Checker");
        classes.get(&checker).ok()?;
        let mut machine = Machine::new(&mut self.state, classes);
        let instance = match make(&mut machine, qualifier, &checker, value) {
            Ok(instance) => Some(instance?),
            Err(Stop::Unsupported(_)) => None,
            Err(stop) => {
                let message = format!("Unable to construct type qualifier checker {checker}");
                self.log_construction(classes, message, stop);
                return None;
            }
        };
        self.all.push(Validator { qualifier: qualifier.to_owned(), instance });
        Some(ValidatorId(self.all.len() - 1))
    }

    fn log_construction(&mut self, classes: &Classes, message: String, stop: Stop) {
        let problems = &classes.problems;
        match stop {
            Stop::Thrown(exception) => {
                let mut machine = Machine::new(&mut self.state, classes);
                let Ok(text) = machine.describe(&exception) else { return };
                if exception.is_instance("java/lang/Exception") {
                    let mut frames = exception.stack_trace();
                    frames.extend(frames_of_construction(true));
                    let exception = JavaException { text, frames, ..JavaException::default() };
                    problems.log_exception(message, exception);
                } else {
                    let (class, detail) = text.split_once(": ").unwrap_or((&text, "null"));
                    let class = class.rsplit(['.', '$']).next().unwrap_or(class);
                    problems.log(format!("{message} due to {class}:{detail}"));
                }
            }
            Stop::Linkage { class, message: detail } => {
                let detail = detail.as_deref().unwrap_or("null");
                problems.log(format!("{message} due to {class}:{detail}"));
            }
            Stop::Raised { class, message: detail } => {
                let text = format!("{}: {}", class.replace('/', "."), detail.unwrap_or_default());
                let frames = frames_of_construction(false);
                let exception = JavaException { text, frames, ..JavaException::default() };
                problems.log_exception(message, exception);
            }
            Stop::Unsupported(_) => {}
        }
    }

    /// `validate`. Without an answer that the interpreter can find, nothing is known.
    // TODO: the original gives the answer of the validator there.
    pub fn validate(
        &mut self,
        classes: &Classes,
        id: ValidatorId,
        constant: Option<&Loadable>,
        source: ConstantSource,
    ) -> When {
        let validator = &mut self.all[id.0];
        let Some([checker, annotation]) = validator.instance.clone() else { return When::Unknown };
        let mut machine = Machine::new(&mut self.state, classes);
        let exception = match ask(&mut machine, checker, annotation, constant) {
            Ok(when) => return when,
            Err(Stop::Thrown(exception)) => exception,
            // TODO: errors end the analysis of the class in the original.
            Err(_) => {
                if machine.is_exhausted() {
                    validator.instance = None;
                }
                return When::Unknown;
            }
        };
        if !exception.is_instance("java/lang/Exception") {
            return When::Unknown;
        }
        if let Ok(text) = machine.describe(&exception) {
            let constant = constant_text(constant);
            let qualifier = &validator.qualifier;
            let message =
                format!("Error executing custom validator for {qualifier} {constant}");
            let mut frames = exception.stack_trace();
            frames.extend(frames_of_validation(source));
            let exception = JavaException { text, frames, ..JavaException::default() };
            classes.problems.log_exception(message, exception);
        }
        When::Unknown
    }
}

/// The checker and the annotation. Nothing if the class is something else.
fn make(
    machine: &mut Machine,
    qualifier: &str,
    checker: &str,
    value: Option<ElementValue>,
) -> Run<Option<[Rc<Object>; 2]>> {
    let class = match machine.find_class(checker) {
        // `ClassNotFoundException`, which is ignored.
        Err(Stop::Linkage { message: Some(missing), .. }) if missing == checker => return Ok(None),
        class => class?,
    };
    if !class.is_subtype(VALIDATOR) {
        return Ok(None);
    }
    if let Some(file) = &class.file {
        check_access(file)?;
    }
    let checker = machine.instantiate(checker)?;
    Ok(Some([checker, machine.annotation(qualifier, value)?]))
}

/// `Reflection.ensureMemberAccess`
fn check_access(class: &ClassFile) -> Run<()> {
    let is_constructor = |name: &str, descriptor: &str| name == "<init>" && descriptor == "()V";
    let mut methods = class.methods.iter();
    let constructor = methods.find(|method| is_constructor(&method.name, &method.descriptor));
    let Some(constructor) = constructor else {
        // TODO: log the InstantiationException.
        return Err(Stop::unsupported("no constructor without parameters"));
    };
    if class.access & constructor.access & ACC_PUBLIC != 0 {
        return Ok(());
    }
    let modifiers = [(ACC_PUBLIC, "public"), (ACC_PROTECTED, "protected"), (ACC_PRIVATE, "private")];
    let modifier = modifiers.iter().find(|(access, _)| constructor.access & access != 0);
    let message = format!(
        "class edu.umd.cs.findbugs.ba.jsr305.TypeQualifierValue cannot access a member of class {} \
         with modifiers \"{}\"",
        class.name.replace('/', "."),
        modifier.map_or("", |(_, name)| name),
    );
    Err(Stop::raised("java/lang/IllegalAccessException", message))
}

fn ask(
    machine: &mut Machine,
    checker: Rc<Object>,
    annotation: Rc<Object>,
    constant: Option<&Loadable>,
) -> Run<When> {
    let constant = match constant {
        None => Value::Null,
        Some(Loadable::Int(value)) => machine.number("I", Value::Int(*value))?,
        Some(Loadable::Long(value)) => machine.number("J", Value::Long(*value))?,
        Some(Loadable::Float(bits)) => machine.number("F", Value::Float(f32::from_bits(*bits)))?,
        Some(Loadable::Double(bits)) => {
            machine.number("D", Value::Double(f64::from_bits(*bits)))?
        }
        Some(Loadable::String(text)) => machine.string(text)?,
        Some(Loadable::Class(_)) => {
            machine.opaque("org/apache/bcel/generic/ObjectType", constant_text(constant))?
        }
        Some(Loadable::Dynamic { .. } | Loadable::Unsupported) => {
            return Err(Stop::unsupported("a constant that BCEL does not know"));
        }
    };
    let method = MemberRef {
        class: VALIDATOR,
        name: "forConstantValue",
        descriptor:
            "(Ljava/lang/annotation/Annotation;Ljava/lang/Object;)Ljavax/annotation/meta/When;",
    };
    let args = vec![Value::Ref(checker), Value::Ref(annotation), constant];
    let when = machine.call_method_of(method, args)?;
    // TODO: null leads to a NullPointerException later in the original.
    let Some(Value::Ref(when)) = when else { return Ok(When::Unknown) };
    Ok(When::named(&when.enum_name()?))
}

fn constant_text(constant: Option<&Loadable>) -> String {
    match constant {
        Some(Loadable::Int(value)) => value.to_string(),
        Some(Loadable::Long(value)) => value.to_string(),
        Some(Loadable::Float(bits)) => float_to_string(f32::from_bits(*bits)),
        Some(Loadable::Double(bits)) => double_to_string(f64::from_bits(*bits)),
        Some(Loadable::String(text)) => text.to_string(),
        Some(Loadable::Class(name)) => name.replace('/', "."),
        None | Some(Loadable::Dynamic { .. } | Loadable::Unsupported) => "null".to_owned(),
    }
}
