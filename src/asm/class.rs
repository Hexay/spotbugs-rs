//! `ClassReader.accept` with the visitor of `ClassParserUsingASM`, down to fields and methods.

use std::rc::Rc;

use super::annotations::{Found, Lines};
use super::failure::{illegal_argument, negative_size, null_pointer, At, Read};
use super::reader::ClassReader;
use super::{References, Relatives};

/// What a method is known by while its code is read.
pub(super) struct Method {
    pub class: Rc<str>,
    pub code: i32,
}

const fn lines(count: u32, target: Option<u32>, descriptor: u32, values: u32) -> Lines {
    Lines { count, target, descriptor, values }
}

const CLASS_ANNOTATIONS: [Lines; 4] = [
    lines(607, None, 611, 615),
    lines(626, None, 630, 634),
    lines(645, Some(649), 651, 655),
    lines(670, Some(674), 676, 680),
];
const FIELD_ANNOTATIONS: [Lines; 4] = [
    lines(1159, None, 1163, 1167),
    lines(1178, None, 1182, 1186),
    lines(1197, Some(1201), 1203, 1207),
    lines(1222, Some(1226), 1228, 1232),
];
const METHOD_ANNOTATIONS: [Lines; 4] = [
    lines(1424, None, 1428, 1432),
    lines(1443, None, 1447, 1451),
    lines(1462, Some(1466), 1468, 1472),
    lines(1487, Some(1491), 1493, 1497),
];

/// Where the attributes of a class are that are read after all of them were seen.
#[derive(Default)]
struct Attributes {
    annotations: Found,
    source_file: Option<Rc<str>>,
    enclosing_method: Option<i32>,
    nest_members: Option<i32>,
    permitted_subclasses: Option<i32>,
    inner_classes: Option<i32>,
    module: Option<i32>,
    record: Option<i32>,
}

pub fn accept(reader: &ClassReader, found: &mut dyn References) -> Read<Relatives> {
    const NAME: &str = "accept";
    let mut offset = reader.header;
    reader.u16(offset).at(NAME, 460)?;
    let class = reader.class(offset + 2).at(NAME, 461)?;
    let superclass = reader.class(offset + 4).at(NAME, 462)?;
    let count = reader.u16(offset + 6).at(NAME, 463)?;
    offset += 8;
    let mut interfaces = Vec::with_capacity(count.into());
    for _ in 0..count {
        interfaces.push(reader.class(offset).at(NAME, 466)?);
        offset += 2;
    }
    let attributes = reader.class_attributes()?;

    // TODO: the frames of the visitor, for a class or an interface without a name.
    let class = class.ok_or_else(|| null_pointer(&[]))?;
    found.class(&class);
    let interfaces: Option<Vec<Rc<str>>> = interfaces.into_iter().collect();
    let interfaces = interfaces.ok_or_else(|| null_pointer(&[]))?;
    interfaces.iter().for_each(|name| found.class(name));
    superclass.iter().for_each(|name| found.class(name));
    let mut relatives = Relatives {
        name: class.to_string(),
        superclass: superclass.as_deref().map(str::to_owned),
        interfaces: interfaces.iter().map(|name| name.to_string()).collect(),
        enclosing: None,
        source_file: attributes.source_file.as_deref().map(str::to_owned),
    };

    if let Some(offset) = attributes.module {
        reader.module(offset).at(NAME, 587)?;
    }
    if let Some(offset) = attributes.enclosing_method {
        let owner = reader.class(offset).at(NAME, 598)?;
        let method = reader.u16(offset + 2).at(NAME, 599)?;
        if method != 0 {
            let item = reader.item(method).at(NAME, 600)?;
            reader.utf8(item).at(NAME, 600)?;
            reader.utf8(item + 2).at(NAME, 601)?;
        }
        owner.iter().for_each(|name| found.class(name));
        relatives.enclosing = owner.as_deref().map(str::to_owned);
    }
    attributes.annotations.read(reader, NAME, CLASS_ANNOTATIONS, false, found)?;
    let listed = [(attributes.nest_members, 704, 707), (attributes.permitted_subclasses, 714, 718)];
    for (offset, count_line, line) in listed {
        let Some(offset) = offset else { continue };
        for index in 0..i32::from(reader.u16(offset).at(NAME, count_line)?) {
            reader.class(offset + 2 + 2 * index).at(NAME, line)?;
        }
    }
    if let Some(offset) = attributes.inner_classes {
        for index in 0..i32::from(reader.u16(offset).at(NAME, 725)?) {
            let entry = offset + 2 + 8 * index;
            let inner = reader.class(entry).at(NAME, 729)?;
            let outer = reader.class(entry + 2).at(NAME, 730)?;
            reader.utf8(entry + 4).at(NAME, 731)?;
            reader.u16(entry + 6).at(NAME, 732)?;
            // TODO: the frames of the visitor.
            let inner = inner.ok_or_else(|| null_pointer(&[]))?;
            if let Some(outer) = outer.filter(|_| inner == class) {
                found.class(&outer);
                relatives.enclosing = Some(outer.to_string());
            }
        }
    }
    if let Some(offset) = attributes.record {
        let mut component = offset + 2;
        for _ in 0..reader.u16(offset).at(NAME, 739)? {
            component = reader.record_component(component).at(NAME, 742)?;
        }
    }

    let fields = reader.u16(offset).at(NAME, 747)?;
    offset += 2;
    for _ in 0..fields {
        offset = reader.field(offset, found).at(NAME, 750)?;
    }
    let methods = reader.u16(offset).at(NAME, 752)?;
    offset = offset.wrapping_add(2);
    for _ in 0..methods {
        offset = reader.method(offset, &class, found).at(NAME, 755)?;
    }
    Ok(relatives)
}

impl ClassReader<'_> {
    fn class_attributes(&self) -> Read<Attributes> {
        const NAME: &str = "accept";
        let mut found = Attributes::default();
        let mut offset = self.first_attribute_offset().at(NAME, 508)?;
        for _ in 0..self.u16(offset.wrapping_sub(2)).at(NAME, 509)? {
            let name = self.utf8(offset).at(NAME, 511)?;
            let name = name.as_deref().unwrap_or_default();
            let length = self.i32(offset.wrapping_add(2)).at(NAME, 512)?;
            offset = offset.wrapping_add(6);
            match name {
                "SourceFile" => found.source_file = self.utf8(offset).at(NAME, 517)?,
                "InnerClasses" => found.inner_classes = Some(offset),
                "EnclosingMethod" => found.enclosing_method = Some(offset),
                "NestHost" => drop(self.class(offset).at(NAME, 523)?),
                "NestMembers" => found.nest_members = Some(offset),
                "PermittedSubclasses" => found.permitted_subclasses = Some(offset),
                "Signature" => drop(self.utf8(offset).at(NAME, 529)?),
                "SourceDebugExtension" => {
                    if self.exceeds(length, offset) {
                        return Err(illegal_argument("")).at(NAME, 540);
                    }
                    let size = usize::try_from(length).map_err(|_| negative_size(length));
                    let size = size.at(NAME, 543)?;
                    self.decode(offset, length, size).at(NAME, 543)?;
                }
                "Record" => found.record = Some(offset),
                "Module" => found.module = Some(offset),
                "ModuleMainClass" => drop(self.class(offset).at(NAME, 554)?),
                "Deprecated" | "Synthetic" | "ModulePackages" | "BootstrapMethods" => {}
                _ if found.annotations.note(name, offset) => {}
                _ => self.unknown_attribute(offset, length).at(NAME, 560)?,
            }
            offset = offset.wrapping_add(length);
        }
        Ok(found)
    }

    /// `readField`, which returns where it ends.
    fn field(&self, start: i32, found: &mut dyn References) -> Read<i32> {
        const NAME: &str = "readField";
        self.u16(start).at(NAME, 1085)?;
        self.utf8(start.wrapping_add(2)).at(NAME, 1086)?;
        self.utf8(start.wrapping_add(4)).at(NAME, 1087)?;
        let mut annotations = Found::default();
        let mut offset = start.wrapping_add(8);
        for _ in 0..self.u16(start.wrapping_add(6)).at(NAME, 1108)? {
            let name = self.utf8(offset).at(NAME, 1112)?;
            let length = self.i32(offset.wrapping_add(2)).at(NAME, 1113)?;
            offset = offset.wrapping_add(6);
            match name.as_deref().unwrap_or_default() {
                "ConstantValue" => {
                    let index = self.u16(offset).at(NAME, 1118)?;
                    if index != 0 {
                        self.constant(index).at(NAME, 1119)?;
                    }
                }
                "Signature" => drop(self.utf8(offset).at(NAME, 1121)?),
                "Deprecated" | "Synthetic" => {}
                name if annotations.note(name, offset) => {}
                _ => self.unknown_attribute(offset, length).at(NAME, 1136)?,
            }
            offset = offset.wrapping_add(length);
        }
        // TODO: `visitField` fails without a descriptor.
        annotations.read(self, NAME, FIELD_ANNOTATIONS, false, found)?;
        Ok(offset)
    }

    /// `readMethod`, which returns where it ends.
    fn method(&self, start: i32, class: &Rc<str>, found: &mut dyn References) -> Read<i32> {
        const NAME: &str = "readMethod";
        self.u16(start).at(NAME, 1273)?;
        self.utf8(start.wrapping_add(2)).at(NAME, 1274)?;
        self.utf8(start.wrapping_add(4)).at(NAME, 1275)?;
        let mut annotations = Found::default();
        let mut parameter_annotations = [(None, 1512), (None, 1518)];
        let (mut code, mut default, mut parameters, mut signature) = (None, None, None, 0);
        let mut offset = start.wrapping_add(8);
        for _ in 0..self.u16(start.wrapping_add(6)).at(NAME, 1310)? {
            let name = self.utf8(offset).at(NAME, 1314)?;
            let length = self.i32(offset.wrapping_add(2)).at(NAME, 1315)?;
            offset = offset.wrapping_add(6);
            match name.as_deref().unwrap_or_default() {
                "Code" => code = Some(offset),
                "Exceptions" => {
                    for index in 0..i32::from(self.u16(offset).at(NAME, 1325)?) {
                        self.class(offset + 2 + 2 * index).at(NAME, 1328)?;
                    }
                }
                "Signature" => signature = self.u16(offset).at(NAME, 1332)?,
                "Deprecated" | "Synthetic" => {}
                "AnnotationDefault" => default = Some(offset),
                "RuntimeVisibleParameterAnnotations" => parameter_annotations[0].0 = Some(offset),
                "RuntimeInvisibleParameterAnnotations" => parameter_annotations[1].0 = Some(offset),
                "MethodParameters" => parameters = Some(offset),
                name if annotations.note(name, offset) => {}
                _ => self.unknown_attribute(offset, length).at(NAME, 1356)?,
            }
            offset = offset.wrapping_add(length);
        }
        if signature != 0 {
            self.text(signature).at(NAME, 1376)?;
        }
        if let Some(offset) = parameters {
            for index in 0..i32::from(self.u8(offset).at(NAME, 1402)?) {
                self.utf8(offset + 1 + 4 * index).at(NAME, 1407)?;
                self.u16(offset + 3 + 4 * index).at(NAME, 1408)?;
            }
        }
        if let Some(offset) = default {
            self.annotation_value(None, offset, 0).at(NAME, 1416)?;
        }
        annotations.read(self, NAME, METHOD_ANNOTATIONS, true, found)?;
        for (offset, line) in parameter_annotations {
            if let Some(offset) = offset {
                self.parameter_annotations(offset, found).at(NAME, line)?;
            }
        }
        if let Some(code) = code {
            self.code(&Method { class: class.clone(), code }, found).at(NAME, 1534)?;
        }
        Ok(offset)
    }
}
