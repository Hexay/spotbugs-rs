//! Ports of `ClassAnnotation`, `MethodAnnotation` and `FieldAnnotation`.

use super::signature::{
    package_of, parameter_types, parse_type, remove_package, return_type, shorten, simple_name,
};
use super::SourceLine;

#[derive(Debug, Clone)]
pub struct ClassAnnotation {
    /// Dotted.
    pub class_name: String,
    pub role: &'static str,
    /// Dotted names of the Java annotations on the class.
    pub java_annotations: Vec<String>,
    pub source_lines: SourceLine,
}

#[derive(Debug, Clone)]
pub struct MethodAnnotation {
    /// Dotted.
    pub class_name: String,
    pub name: String,
    pub signature: String,
    pub is_static: bool,
    pub role: &'static str,
    /// Dotted names of the Java annotations on the method.
    pub java_annotations: Vec<String>,
    /// `None` if the original does not look the method up.
    pub source_lines: Option<SourceLine>,
}

#[derive(Debug, Clone)]
pub struct FieldAnnotation {
    /// Dotted.
    pub class_name: String,
    pub name: String,
    pub signature: String,
    /// The generic signature, which only fields that a value was loaded from come with.
    pub source_signature: Option<String>,
    pub is_static: bool,
    pub role: &'static str,
    /// Dotted names of the Java annotations on the field.
    pub java_annotations: Vec<String>,
    pub source_lines: SourceLine,
}

impl ClassAnnotation {
    pub const DEFAULT_ROLE: &'static str = "CLASS_DEFAULT";
    pub const ANNOTATION_ROLE: &'static str = "CLASS_ANNOTATION";
    pub const ANONYMOUS_ROLE: &'static str = "CLASS_ANONYMOUS";
    pub const EXCEPTION_ROLE: &'static str = "CLASS_EXCEPTION";
    pub const IMPLEMENTED_INTERFACE_ROLE: &'static str = "CLASS_IMPLEMENTED_INTERFACE";
    pub const INTERFACE_ROLE: &'static str = "INTERFACE_TYPE";
    pub const SUBCLASS_ROLE: &'static str = "CLASS_SUBCLASS";
    pub const SUPERCLASS_ROLE: &'static str = "CLASS_SUPERCLASS";
    pub const TYPE_QUALIFIER_ROLE: &'static str = "CLASS_TYPE_QUALIFIER";

    /// The class name up to its first `$`.
    pub fn top_level_class(&self) -> &str {
        match self.class_name.find('$') {
            Some(i) if i > 0 => &self.class_name[..i],
            _ => &self.class_name,
        }
    }

    pub(super) fn format(&self, key: &str, primary: Option<&ClassAnnotation>) -> Option<String> {
        Some(match key {
            "" | "hash" => self.class_name.clone(),
            "givenClass" => shorten(package_of(&primary?.class_name), &self.class_name).to_owned(),
            "excludingPackage" => remove_package(&self.class_name).to_owned(),
            "simpleName" => simple_name(&self.class_name).to_owned(),
            _ => return None,
        })
    }
}

impl MethodAnnotation {
    pub const DEFAULT_ROLE: &'static str = "METHOD_DEFAULT";
    pub const CALLED_ROLE: &'static str = "METHOD_CALLED";
    pub const EQUALS_USED_ROLE: &'static str = "METHOD_EQUALS_USED";
    pub const RETURN_VALUE_ROLE: &'static str = "METHOD_RETURN_VALUE_OF";
    pub const SHOULD_CALL_ROLE: &'static str = "SHOULD_CALL";
    pub const ALTERNATIVE_TARGET_ROLE: &'static str = "METHOD_ALTERNATIVE_TARGET";
    pub const CONSTRUCTOR_ROLE: &'static str = "METHOD_CONSTRUCTOR";
    pub const SUPERCLASS_CONSTRUCTOR_ROLE: &'static str = "METHOD_SUPERCLASS_CONSTRUCTOR";
    pub const INHERITED_ROLE: &'static str = "METHOD_INHERITED";
    pub const MEANT_TO_OVERRIDE_ROLE: &'static str = "METHOD_DID_YOU_MEAN_TO_OVERRIDE";
    pub const OVERRIDDEN_ROLE: &'static str = "METHOD_OVERRIDDEN";

    /// `getFullMethod`
    pub fn full_name(&self) -> String {
        self.format("", None).unwrap_or_default()
    }

    /// `MethodAnnotation.equals`
    pub fn is_same_method(&self, other: &Self) -> bool {
        self.class_name == other.class_name
            && self.name == other.name
            && self.signature == other.signature
    }

    pub(super) fn format(&self, key: &str, primary: Option<&ClassAnnotation>) -> Option<String> {
        let package = primary.map_or("", |p| package_of(&p.class_name));
        Some(match key {
            "" => {
                let class = self.class_name.strip_prefix("java.lang.").unwrap_or(&self.class_name);
                self.qualified(class)
            }
            "givenClass" => {
                if self.name != "<init>" && self.class_name == primary?.class_name {
                    self.source_name() + &self.short_parameters()
                } else {
                    self.qualified(shorten(package, &self.class_name))
                }
            }
            "name" => self.name.clone(),
            "nameAndSignature" => self.source_name() + &self.short_parameters(),
            "shortMethod" => format!("{}.{}(...)", self.class_name, self.name),
            "hash" => {
                let parameters = parameter_types(&self.signature).join(",");
                format!("{}.{}({parameters})", self.class_name, self.name)
            }
            "returnType" => shorten(package, &return_type(&self.signature)).to_owned(),
            _ => return None,
        })
    }

    fn qualified(&self, class: &str) -> String {
        if self.name == "<init>" {
            format!("new {class}{}", self.short_parameters())
        } else {
            format!("{class}.{}{}", self.source_name(), self.short_parameters())
        }
    }

    fn source_name(&self) -> String {
        match self.name.as_str() {
            "<clinit>" => format!("<static initializer for {}>", simple_name(&self.class_name)),
            "<init>" => simple_name(&self.class_name).to_owned(),
            name => name.to_owned(),
        }
    }

    fn short_parameters(&self) -> String {
        let types = parameter_types(&self.signature);
        let short: Vec<&str> = types.iter().map(|t| remove_package(t)).collect();
        format!("({})", short.join(", "))
    }
}

impl FieldAnnotation {
    pub const DID_YOU_MEAN_ROLE: &'static str = "FIELD_DID_YOU_MEAN";
    pub const DEFAULT_ROLE: &'static str = "FIELD_DEFAULT";
    pub const LOADED_FROM_ROLE: &'static str = "FIELD_VALUE_OF";
    pub const ON_ROLE: &'static str = "FIELD_ON";
    pub const INVOKED_ON_ROLE: &'static str = "FIELD_INVOKED_ON";
    pub const ARGUMENT_ROLE: &'static str = "FIELD_ARGUMENT";
    pub const STORED_ROLE: &'static str = "FIELD_STORED";

    /// `FieldAnnotation.equals`
    pub fn is_same_field(&self, other: &Self) -> bool {
        self.class_name == other.class_name
            && self.name == other.name
            && self.signature == other.signature
            && self.is_static == other.is_static
    }

    pub(super) fn format(&self, key: &str, primary: Option<&ClassAnnotation>) -> Option<String> {
        Some(match key {
            "" | "hash" => format!("{}.{}", self.class_name, self.name),
            "givenClass" => {
                let primary = &primary?.class_name;
                let class = match package_of(primary) {
                    "" if self.class_name == *primary => return Some(self.name.clone()),
                    _ if self.class_name == *primary => remove_package(&self.class_name),
                    package => shorten(package, &self.class_name),
                };
                format!("{class}.{}", self.name)
            }
            "name" => self.name.clone(),
            "fullField" => {
                let modifier = if self.is_static { "static " } else { "" };
                let (kind, _) = parse_type(&self.signature);
                format!("{modifier}{kind} {}.{}", self.class_name, self.name)
            }
            _ => return None,
        })
    }
}
