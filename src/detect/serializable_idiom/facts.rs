use crate::classfile::ClassFile;
use crate::detect::context::{
    ClassContext, ACC_ABSTRACT, ACC_INTERFACE, ACC_PRIVATE, ACC_TRANSIENT,
};

pub const EXTERNALIZABLE: &str = "java/io/Externalizable";
const SERIALIZABLE: &str = "java/io/Serializable";
pub const READ_OBJECT: (&str, &str) = ("readObject", "(Ljava/io/ObjectInputStream;)V");
pub const WRITE_OBJECT: (&str, &str) = ("writeObject", "(Ljava/io/ObjectOutputStream;)V");
pub const READ_NO_DATA: (&str, &str) = ("readObjectNoData", "()V");

/// What is known about the visited class, at first from its declaration.
#[derive(Default)]
pub struct Facts {
    pub is_abstract: bool,
    pub is_anonymous: bool,
    pub has_outer_instance: bool,
    pub is_serializable: bool,
    pub is_directly_serializable: bool,
    /// According to `ExplicitSerialization`.
    pub is_serialized_somewhere: bool,
    pub is_externalizable: bool,
    pub is_directly_externalizable: bool,
    pub is_gui_class: bool,
    pub is_ejb: bool,
    pub is_jsp: bool,
    pub superclass_is_serializable: bool,
    pub superclass_has_read_object: bool,
    pub superclass_has_constructor: bool,
    pub has_version_id: bool,
    pub has_transient_field: bool,
    pub has_synthetic_member: bool,
    pub has_public_constructor: bool,
    pub has_synchronized_method: bool,
    pub synchronizes_write_object: bool,
    pub has_read_external: bool,
    pub has_write_external: bool,
    pub has_read_object: bool,
    pub has_read_resolve: bool,
    pub has_write_object: bool,
}

impl Facts {
    /// `visit(JavaClass)`
    pub fn of(context: &ClassContext) -> Self {
        let ClassContext { class, shared, .. } = context;
        let is_a = |supertype| shared.classes.is_subtype(&class.name, supertype);
        let mut facts = Self {
            is_abstract: class.access & (ACC_ABSTRACT | ACC_INTERFACE) != 0,
            is_anonymous: is_anonymous(&class.name),
            has_outer_instance: class.fields.iter().any(|field| field.name == "this$0"),
            is_ejb: is_a("javax/ejb/SessionBean") || is_a("jakarta/ejb/SessionBean"),
            is_jsp: context.is_jsp(),
            is_gui_class: is_gui_class(context),
            superclass_has_constructor: true,
            ..Self::default()
        };
        for name in &class.interfaces {
            if name == EXTERNALIZABLE {
                facts.is_directly_externalizable = true;
                facts.is_externalizable = true;
            } else if name == SERIALIZABLE {
                facts.is_directly_serializable = true;
                break;
            }
        }
        facts.is_serializable = facts.is_directly_serializable;
        if !facts.is_serializable {
            facts.is_externalizable |= is_a(EXTERNALIZABLE);
            facts.is_serializable = is_a(SERIALIZABLE);
        }
        facts.superclass_is_serializable = facts.is_serializable && !facts.is_directly_serializable;
        facts.look_at_superclass(context);
        if facts.is_serializable {
            facts.look_at_members(class);
        }
        facts
    }

    /// Whether objects of the class are rarely serialized although they could be.
    pub fn is_rarely_serialized(&self) -> bool {
        self.is_gui_class || self.is_ejb || self.is_jsp
    }

    /// `strongEvidenceForIntendedSerialization`
    pub fn is_meant_to_be_serialized(&self) -> bool {
        self.is_serialized_somewhere
            || self.is_directly_serializable
            || self.has_read_object
            || self.has_read_resolve
            || self.has_write_object
            || self.has_transient_field
    }

    pub fn priority(&self, likelihood: f64, bias: f64) -> i32 {
        use crate::bugs::NORMAL_PRIORITY;
        let priority = (1.9 + likelihood * 3.0 + bias) as i32;
        if self.is_meant_to_be_serialized() || self.has_version_id && priority > NORMAL_PRIORITY {
            priority - 1
        } else {
            priority.max(NORMAL_PRIORITY)
        }
    }

    fn look_at_superclass(&mut self, context: &ClassContext) {
        let classes = &context.shared.classes;
        let Some(name) = &context.class.superclass else { return };
        let Some(superclass) = classes.problems.check(classes.get(name)) else { return };
        let Ok(is_serializable) = classes.is_known_subtype(name, SERIALIZABLE) else { return };
        self.superclass_is_serializable = is_serializable;
        let has = |(name, descriptor), is_private| {
            superclass.methods.iter().any(|m| {
                (&*m.name, &*m.descriptor) == (name, descriptor)
                    && (m.access & ACC_PRIVATE != 0) == is_private
            })
        };
        self.superclass_has_constructor = has(("<init>", "()V"), false);
        self.superclass_has_read_object = has(READ_OBJECT, true);
    }

    fn look_at_members(&mut self, class: &ClassFile) {
        for method in &class.methods {
            let signature = (&*method.name, &*method.descriptor);
            self.has_read_object |= signature == READ_OBJECT || signature == READ_NO_DATA;
            self.has_write_object |= signature == WRITE_OBJECT;
            self.has_read_resolve |= signature.0 == "readResolve" && signature.1.starts_with("()");
        }
        self.has_transient_field = class.fields.iter().any(|f| f.access & ACC_TRANSIENT != 0);
    }
}

fn is_anonymous(name: &str) -> bool {
    let outer = name.trim_end_matches(|c: char| c.is_ascii_digit());
    outer.len() < name.len() && outer.len() > 1 && outer.ends_with('$')
}

fn is_gui_class(context: &ClassContext) -> bool {
    const SUPERTYPES: [&str; 5] = [
        "java/lang/Throwable",
        "java/awt/Component",
        "java/awt/Component$AccessibleAWTComponent",
        "java/awt/event/ActionListener",
        "java/util/EventListener",
    ];
    let classes = &context.shared.classes;
    if SUPERTYPES.iter().any(|supertype| classes.is_subtype(&context.class.name, supertype)) {
        return true;
    }
    let mut next = Some(context.class.name.clone());
    while let Some(name) = next {
        if name.starts_with("java/awt") || name.starts_with("javax/swing") {
            return true;
        }
        next = classes.get(&name).ok().and_then(|class| class.superclass.clone());
    }
    false
}
