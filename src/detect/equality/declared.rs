//! What a class declares of `equals`, `hashCode` and `compareTo`: the part of `FindHEmismatch` that
//! visits the members.

use super::EQUALS;
use crate::bugs::{BugReporter, LOW_PRIORITY};
use crate::classfile::instructions::op;
use crate::classfile::Member;
use crate::detect::context::{
    is_synthetic, ClassContext, ACC_ABSTRACT, ACC_PRIVATE, ACC_PUBLIC, ACC_STATIC,
};

const ACC_TRANSIENT: u16 = 0x0080;
const OBJECT: &str = "java/lang/Object";

#[derive(Default)]
pub struct Declared<'a> {
    pub has_fields: bool,
    pub hash_code: Option<&'a Member>,
    pub equals_object: Option<&'a Member>,
    pub equals_self: Option<&'a Member>,
    /// `equals` for the superclass.
    pub equals_other: Option<&'a Member>,
    /// `equals_object`, or else the first `equals_self`.
    pub equals: Option<&'a Member>,
    /// `equals` compares references or only checks the class.
    pub is_trivial_equals: bool,
    pub compare_to: Option<&'a Member>,
    pub compare_to_object: Option<&'a Member>,
    pub compare_to_self: Option<&'a Member>,
    pub has_compare_to_bridge: bool,
}

impl<'a> Declared<'a> {
    pub fn in_class(class: &ClassContext<'a>, bugs: &mut BugReporter) -> Self {
        let mut this = Self {
            has_fields: class.class.fields.iter().any(|field| {
                field.access & (ACC_STATIC | ACC_TRANSIENT) == 0
                    && !field.name.starts_with("this$")
                    && !is_synthetic(field)
            }),
            ..Self::default()
        };
        for method in class.class.methods.iter().filter(|m| m.access & ACC_STATIC == 0) {
            this.add(class, method, bugs);
        }
        this
    }

    fn add(&mut self, class: &ClassContext, method: &'a Member, bugs: &mut BugReporter) {
        let Member { name, descriptor, access, .. } = method;
        let (name, descriptor) = (name.as_str(), descriptor.as_str());
        let own = class.class.name.as_str();
        let parameter = |returned| {
            let class = descriptor.strip_prefix("(L")?.strip_suffix(returned)?;
            Some(class).filter(|class| !class.is_empty() && !class.contains(';'))
        };
        let is_abstract = access & ACC_ABSTRACT != 0;
        let abstract_kind = match name {
            "equals" if parameter(";)Z") == Some(own) => Some("EQ_ABSTRACT_SELF"),
            "compareTo" if parameter(";)I") == Some(own) => Some("CO_ABSTRACT_SELF"),
            _ => None,
        };
        if let Some(kind) = abstract_kind.filter(|_| is_abstract) {
            bugs.report(class.bug(kind, LOW_PRIORITY));
        } else if (name, descriptor) == ("hashCode", "()I") {
            self.hash_code = Some(method);
        } else if access & ACC_PUBLIC != 0 && name == EQUALS.0 {
            let Some(parameter) = parameter(";)Z") else { return };
            if parameter == OBJECT {
                self.equals = Some(method);
                self.equals_object = Some(method);
                let code = method.code().filter(|_| !is_abstract);
                self.is_trivial_equals |= code.is_some_and(|code| is_trivial(&code.bytecode));
            } else if parameter == own {
                self.equals_self = Some(method);
                self.equals = self.equals.or(Some(method));
            } else if class.class.superclass.as_deref() == Some(parameter)
                && !is_defined_above(class, method, bugs)
            {
                self.equals_other = Some(method);
            }
        } else if name == "compareTo" && descriptor.ends_with(")I") {
            self.has_compare_to_bridge |= is_synthetic(method);
            let parameter = parameter(";)I");
            if parameter == Some(OBJECT) {
                self.compare_to_object = Some(method);
                self.compare_to = Some(method);
            } else if parameter == Some(own) {
                self.compare_to_self = Some(method);
                self.compare_to = Some(method);
            }
        }
    }
}

/// `Lookup.findSuperDefiner`
fn is_defined_above(class: &ClassContext, method: &Member, bugs: &BugReporter) -> bool {
    let classes = &class.shared.classes;
    let mut next = classes.superclass(class.class);
    while let Some(superclass) = bugs.check_class(next).flatten() {
        let is_defined = superclass.methods.iter().any(|known| {
            (&known.name, &known.descriptor) == (&method.name, &method.descriptor)
                && known.access & (ACC_PRIVATE | ACC_STATIC) == 0
        });
        if is_defined {
            return true;
        }
        next = classes.superclass(&superclass);
    }
    false
}

fn is_trivial(code: &[u8]) -> bool {
    let is_boolean = |opcode: u8| matches!(opcode, op::ICONST_0 | op::ICONST_1);
    let is_identity = || {
        matches!(code[..2], [op::ALOAD_0, op::ALOAD_1] | [op::ALOAD_1, op::ALOAD_0])
            && matches!(code[2], op::IF_ACMPEQ | op::IF_ACMPNE)
            && is_boolean(code[5])
    };
    match code.len() {
        5 => code[1] == op::INSTANCEOF,
        9 => is_identity() && code[6] == op::IRETURN && is_boolean(code[7]) && code[8] == op::IRETURN,
        11 => is_identity() && code[6] == op::GOTO && is_boolean(code[9]) && code[10] == op::IRETURN,
        15 => code[1] == op::INSTANCEOF && code[11] == op::INVOKESPECIAL,
        _ => false,
    }
}
