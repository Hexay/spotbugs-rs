//! `Attribute` and those of its subclasses that have a fixed size.

use super::args::{grouped, require,require0, require_index, require_length};
use super::failure::{class_format, fail, At, Read};
use super::parser::Parser;

const MAX_NESTING_DEPTH: u32 = 64;
const MAX_UNKNOWN_LENGTH: usize = 1_000_000;

impl Parser<'_> {
    /// `readAttribute`, which returns the index of the name if it is a `SourceFile`.
    pub fn attribute(&mut self) -> Read<Option<u16>> {
        if self.depth == MAX_NESTING_DEPTH {
            let message = format!(
                "Attributes are nested more than {MAX_NESTING_DEPTH} levels deep; if this is a valid \
                 class file, raise the limit with the system property \
                 org.apache.bcel.classfile.Attribute.maxNestingDepth."
            );
            return class_format(&message).at("Attribute", "readAttribute", 141);
        }
        self.depth += 1;
        let found = self.known_attribute().at("Attribute", "readAttribute", 145);
        self.depth -= 1;
        found
    }

    /// `readAttribute0`
    fn known_attribute(&mut self) -> Read<Option<u16>> {
        const THIS: (&str, &str) = ("Attribute", "readAttribute0");
        let name = self.input.u16().at(THIS.0, THIS.1, 176)?;
        let name = self.constants.utf8(name).at(THIS.0, THIS.1, 177)?;
        let length = self.input.i32().at(THIS.0, THIS.1, 180)?;
        let (read, line) = match &*name {
            "SourceFile" => return self.source_file(length).at(THIS.0, THIS.1, 201).map(Some),
            "ConstantValue" => (self.constant_value(length), 199),
            "Code" => (self.code(length), 203),
            "Exceptions" => (self.indexes("ExceptionTable", length, [85, 72], 73), 205),
            "LineNumberTable" => (self.line_numbers(length), 207),
            "LocalVariableTable" => {
                (self.local_variables("LocalVariableTable", length, [71, 54], 55, 58), 209)
            }
            "InnerClasses" => (self.inner_classes(length), 211),
            "Synthetic" => (empty("Synthetic", length, [57, 71]), 213),
            "Deprecated" => (empty("Deprecated", length, [64, 78]), 215),
            "PMGClass" => (self.pmg_class(length), 217),
            "Signature" => (self.signature(length), 219),
            "StackMap" => (self.unknown(length), 224),
            "RuntimeVisibleAnnotations" => (self.annotations(&name, length), 226),
            "RuntimeInvisibleAnnotations" => (self.annotations(&name, length), 228),
            "RuntimeVisibleParameterAnnotations" => (self.parameter_annotations(&name, length), 230),
            "RuntimeInvisibleParameterAnnotations" => (self.parameter_annotations(&name, length), 232),
            "AnnotationDefault" => (self.annotation_default(length), 234),
            "LocalVariableTypeTable" => {
                (self.local_variables("LocalVariableTypeTable", length, [89, 72], 73, 76), 236)
            }
            "EnclosingMethod" => (self.enclosing_method(length), 238),
            "StackMapTable" => (self.stack_map(length), 242),
            "BootstrapMethods" => (self.bootstrap_methods(length), 244),
            "MethodParameters" => (self.method_parameters(length), 246),
            "Module" => (self.module(length), 248),
            "ModulePackages" => (self.indexes("ModulePackages", length, [64, 51], 52), 250),
            "ModuleMainClass" => (self.class_index("ModuleMainClass", length), 252),
            "NestHost" => (self.class_index("NestHost", length), 254),
            "NestMembers" => (self.indexes("NestMembers", length, [65, 52], 53), 256),
            "Record" => (self.record(length), 258),
            "PermittedSubclasses" => {
                (self.indexes("PermittedSubclasses", length, [66, 53], 54), 260)
            }
            _ => (self.unknown(length), 197),
        };
        read.at(THIS.0, THIS.1, line)?;
        Ok(None)
    }

    fn source_file(&mut self, length: i32) -> Read<u16> {
        const CLASS: &str = "SourceFile";
        let index = self.input.u16().init(CLASS, &[49])?;
        require(length, 2, "SourceFile length attribute").init(CLASS, &[64, 49])?;
        let name = "SourceFile source file index";
        require_index(index, self.constants.len(), name).init(CLASS, &[65, 49])?;
        Ok(index)
    }

    fn constant_value(&mut self, length: i32) -> Read<()> {
        self.input.u16().init("ConstantValue", &[66])?;
        require(length, 2, "ConstantValue attribute length").init("ConstantValue", &[78, 66])
    }

    fn pmg_class(&mut self, length: i32) -> Read<()> {
        self.input.u16s(2).init("PMGClass", &[48])?;
        require(length, 4, "PMG attribute length").init("PMGClass", &[61, 48])
    }

    fn signature(&mut self, length: i32) -> Read<()> {
        let index = self.input.u16().init("Signature", &[200])?;
        require(length, 2, "Signature length attribute").init("Signature", &[212, 200])?;
        self.constants.utf8(index).init("Signature", &[215, 200]).map(drop)
    }

    fn enclosing_method(&mut self, length: i32) -> Read<()> {
        const CLASS: &str = "EnclosingMethod";
        let class = self.input.u16().init(CLASS, &[51])?;
        self.input.u16().init(CLASS, &[51])?;
        require(length, 4, "EnclosingMethod attribute length").init(CLASS, &[55, 51])?;
        let name = "EnclosingMethod class index";
        require_index(class, self.constants.len(), name).init(CLASS, &[56, 51])
    }

    /// `ModuleMainClass` and `NestHost` have the same lines.
    fn class_index(&mut self, class: &str, length: i32) -> Read<()> {
        attribute_length(class, length).init(class, &[62, 49])?;
        self.input.u16().init(class, &[50]).map(drop)
    }

    fn unknown(&mut self, length: i32) -> Read<()> {
        const CLASS: &str = "Unknown";
        attribute_length(CLASS, length).init(CLASS, &[61, 81])?;
        let length = length as usize;
        if length > MAX_UNKNOWN_LENGTH {
            let [length, max] = [length, MAX_UNKNOWN_LENGTH].map(|n| grouped(n as i64));
            let message = format!(
                "Unknown attribute length {length} > {max}; use the \
                 BCEL.Attribute.Unknown.max_attribute_length system property to increase the limit."
            );
            return fail("java.io.IOException", &message, &[]).init(CLASS, &[85]);
        }
        self.input.skip(length).init(CLASS, &[88])
    }
}

/// `Attribute.<init>`
pub fn attribute_length(class: &str, length: i32) -> Read<()> {
    require_length(length, class).init("Attribute", &[319])
}

fn empty(class: &str, length: i32, lines: [u32; 2]) -> Read<()> {
    require0(length, &format!("{class} attribute length")).init(class, &lines)
}
