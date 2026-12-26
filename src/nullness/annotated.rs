//! The Java annotations that `ClassParserUsingASM` finds on classes and their members.

use crate::analysis::bridged_method;
use crate::classfile::annotations::{
    read_annotations, read_parameter_annotations, read_type_annotations, Annotation,
};
use crate::classfile::descriptor::argument_count;
use crate::classfile::instructions::{op, Instructions};
use crate::classfile::{Attribute, ClassFile, Member};
use crate::java::JavaHashMap;

const METHOD_RETURN: u8 = 0x14;
const METHOD_FORMAL_PARAMETER: u8 = 0x16;
const ACC_STATIC: u16 = 0x0008;
const ACC_VARARGS: u16 = 0x0080;

/// By slashed class name. A second annotation of the same class replaces the first.
pub type Annotations = JavaHashMap<String, Annotation>;

/// The slashed name of the class of an annotation.
pub fn class_of(annotation: &Annotation) -> &str {
    let descriptor = annotation.descriptor.as_str();
    let name = descriptor.strip_prefix('L').and_then(|d| d.strip_suffix(';'));
    name.unwrap_or(descriptor)
}

pub fn insert(annotations: &mut Annotations, annotation: Annotation) {
    annotations.insert(class_of(&annotation).to_owned(), annotation);
}

/// Those of a class or a field.
pub fn declared_on(class: &ClassFile, attributes: &[Attribute]) -> Annotations {
    let mut found = Annotations::with_capacity(4);
    for data in raw(attributes, "Annotations") {
        for annotation in read_annotations(data, &class.constants).unwrap_or_default() {
            insert(&mut found, annotation);
        }
    }
    found
}

pub fn of_method(class: &ClassFile, method: &Member) -> Annotations {
    let mut found = declared_on(class, &method.attributes);
    for (sort, _, annotation) in type_annotations(class, method) {
        if sort == METHOD_RETURN {
            insert(&mut found, annotation);
        }
    }
    found
}

/// The annotations of a parameter, for a bridge method those of the method that it was made for.
pub fn of_parameter(class: &ClassFile, method: &Member, parameter: usize) -> Annotations {
    let method = bridged_method(class, method).unwrap_or(method);
    let count = argument_count(&method.descriptor);
    let mut found = Annotations::new();
    if method.access & ACC_VARARGS != 0 && parameter + 1 == count {
        return found;
    }
    for (sort, index, annotation) in type_annotations(class, method) {
        if sort == METHOD_FORMAL_PARAMETER && usize::from(index) == parameter {
            insert(&mut found, annotation);
        }
    }
    for data in raw(&method.attributes, "ParameterAnnotations") {
        let known = read_parameter_annotations(data, &class.constants).unwrap_or_default();
        // The compiler leaves out the synthetic parameters, which come first.
        let index = (parameter + known.len()).checked_sub(count);
        for annotation in index.and_then(|index| known.get(index)).into_iter().flatten() {
            insert(&mut found, annotation.clone());
        }
    }
    found
}

/// Sort, parameter and annotation of those that apply to a whole type.
fn type_annotations(class: &ClassFile, method: &Member) -> Vec<(u8, u8, Annotation)> {
    let known = raw(&method.attributes, "TypeAnnotations")
        .flat_map(|data| read_type_annotations(data, &class.constants).unwrap_or_default());
    known.filter(|a| a.whole_type).map(|a| (a.sort, a.parameter, a.annotation)).collect()
}

/// The contents of `RuntimeVisible<kind>`, then those of `RuntimeInvisible<kind>`.
fn raw<'a>(attributes: &'a [Attribute], kind: &'a str) -> impl Iterator<Item = &'a [u8]> {
    ["RuntimeVisible", "RuntimeInvisible"].into_iter().filter_map(move |prefix| {
        attributes.iter().find_map(|attribute| match attribute {
            Attribute::Other { name, data } if name.strip_prefix(prefix) == Some(kind) => {
                Some(data.as_slice())
            }
            _ => None,
        })
    })
}

/// `XMethod.isVariableSynthetic`: whether a local variable comes from the compiler, as far as its
/// use and the lack of a name tell. The shifts only use 32 bits, as in the original.
pub fn is_synthetic_variable(class: &ClassFile, method: &Member, variable: usize) -> bool {
    let bit = |variable: usize| i64::from(1i32.wrapping_shl(variable as u32));
    let Some(code) = method.code().filter(|_| variable < 64) else { return false };
    let named = code.attributes.iter().filter_map(|attribute| match attribute {
        Attribute::LocalVariables(variables) => Some(variables),
        _ => None,
    });
    let named = named.flatten().map(|v| usize::from(v.index)).filter(|index| *index < 64);
    let named = named.fold(0, |bits, index| bits | bit(index));
    let outer = outer_object_parameters(class, method, &code.bytecode);
    let mut synthetic = outer.iter().filter(|v| **v < 64).fold(0, |bits, v| bits | bit(*v));
    if named != 0 {
        synthetic |= !named;
    }
    synthetic & bit(variable) != 0
}

enum Loaded {
    Other,
    This,
    ThisAnd(usize),
}

/// Parameters that are stored in fields like `this$0`.
fn outer_object_parameters(class: &ClassFile, method: &Member, bytecode: &[u8]) -> Vec<usize> {
    let mut found = Vec::new();
    let mut loaded = Loaded::Other;
    for instruction in Instructions::new(bytecode).map_while(Result::ok) {
        // Loads and stores count alike, and most instructions without an operand change nothing.
        loaded = match (instruction.opcode, instruction.register(), loaded) {
            (op::IINC, ..) => Loaded::Other,
            (_, Some(0), Loaded::Other) if method.access & ACC_STATIC == 0 => Loaded::This,
            (_, Some(variable), Loaded::This) if variable > 0 => Loaded::ThisAnd(variable.into()),
            (_, Some(_), _) => Loaded::Other,
            (op::GETSTATIC..=op::PUTFIELD, _, state) => {
                let field = class.constants.member(instruction.index());
                if let (op::PUTFIELD, Loaded::ThisAnd(variable), Ok(field)) =
                    (instruction.opcode, state, field)
                {
                    if field.class == class.name && field.name.starts_with("this$") {
                        found.push(variable);
                    }
                }
                Loaded::Other
            }
            (op::BIPUSH | op::SIPUSH | op::NEW..=op::ANEWARRAY, ..)
            | (op::CHECKCAST | op::INSTANCEOF | op::MULTIANEWARRAY, ..) => Loaded::Other,
            (_, _, state) => state,
        };
    }
    found
}
