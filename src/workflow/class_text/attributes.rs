//! What `toString` of BCEL's attributes returns.

use super::constants::value;
use super::signature::{access_prefix, compact, type_name};
use super::{annotations, module, read_attributes, stack_map, LocalVariable};
use crate::classfile::reader::{Reader, Result};
use crate::classfile::ConstantPool;
use crate::java::LINE_END;

pub struct Attribute<'a> {
    pub name: &'a str,
    pub data: &'a [u8],
}

const LONGEST_LINE: usize = 72;
const SHOWN_BYTES: usize = 10;

pub fn text(attribute: &Attribute, pool: &ConstantPool) -> Result<String> {
    let r = &mut Reader::new(attribute.data);
    let class = |index| Ok(compact(pool.class_name(index)?, false));
    Ok(match attribute.name {
        name @ ("Code" | "EnclosingMethod" | "RuntimeVisibleParameterAnnotations"
        | "RuntimeInvisibleParameterAnnotations" | "AnnotationDefault" | "MethodParameters") => {
            name.to_owned()
        }
        "Synthetic" => "Synthetic".to_owned(),
        "Deprecated" => "Deprecated: true".to_owned(),
        "SourceFile" => format!("SourceFile: {}", pool.utf8(r.u16()?)?),
        "Signature" => format!("Signature: {}", pool.utf8(r.u16()?)?),
        "ConstantValue" => constant_value(pool, r.u16()?)?,
        "Exceptions" => {
            format!("Exceptions: {}", r.list(|r| class(r.u16()?))?.join(", "))
        }
        "LineNumberTable" => line_numbers(r)?,
        "LocalVariableTable" => variables(r, pool, "LocalVariable")?,
        "LocalVariableTypeTable" => variables(r, pool, "LocalVariableTypes")?,
        "InnerClasses" => listed("InnerClasses", r.list(|r| inner_class(r, pool))?),
        "PMGClass" => {
            let class = pool.utf8(r.u16()?)?;
            format!("PMGClass({}, {class})", pool.utf8(r.u16()?)?)
        }
        name @ ("RuntimeVisibleAnnotations" | "RuntimeInvisibleAnnotations") => {
            format!("{name}:\n  {}", annotations::read_all(r, pool)?.join("\n  "))
        }
        "StackMapTable" => stack_map::text(r, pool)?,
        "BootstrapMethods" => bootstrap_methods(r, pool)?,
        "Module" => module::text(r, pool)?,
        name @ ("ModulePackages" | "NestMembers" | "PermittedSubclasses") => {
            listed(name, r.list(|r| Ok(format!("  {}", value(pool, r.u16()?)?)))?)
        }
        name @ ("ModuleMainClass" | "NestHost") => format!("{name}: {}", class(r.u16()?)?),
        "Record" => listed("Record", r.list(|r| Ok(format!("  {}", component(r, pool)?)))?),
        name => unknown(name, attribute.data),
    })
}

/// A count and a line for each.
fn listed(name: &str, items: Vec<String>) -> String {
    let lines: String = items.iter().map(|item| format!("\n{item}")).collect();
    format!("{name}({}):{lines}", items.len())
}

fn unknown(name: &str, data: &[u8]) -> String {
    if data.is_empty() {
        return format!("(Unknown attribute {name})");
    }
    let shown = data.iter().take(SHOWN_BYTES).map(|byte| format!("{byte:02x}"));
    let shown = shown.collect::<Vec<_>>().join(" ");
    let rest = if data.len() > SHOWN_BYTES { "... (truncated)" } else { "" };
    format!("(Unknown attribute {name}: {shown}{rest})")
}

pub fn constant_value(pool: &ConstantPool, index: u16) -> Result<String> {
    use crate::classfile::Constant;
    let Constant::String(text) = pool.get(index)? else { return value(pool, index) };
    let mut out = String::from('"');
    for c in pool.utf8(*text)?.chars() {
        match c {
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '"' | '\'' | '\\' => out.extend(['\\', c]),
            c => out.push(c),
        }
    }
    out.push('"');
    Ok(out)
}

fn line_numbers(r: &mut Reader) -> Result<String> {
    let numbers = r.list(|r| Ok(format!("LineNumber({}, {})", r.u16()?, r.u16()?)))?;
    let (mut out, mut line) = (String::new(), String::new());
    for (index, number) in numbers.iter().enumerate() {
        line += number;
        if index + 1 < numbers.len() {
            line += ", ";
            if line.len() > LONGEST_LINE {
                out += &line;
                out += LINE_END;
                line.clear();
            }
        }
    }
    Ok(out + &line)
}

pub fn read_variables(r: &mut Reader, pool: &ConstantPool) -> Result<Vec<LocalVariable>> {
    r.list(|r| {
        Ok(LocalVariable {
            start: r.u16()?,
            length: r.u16()?,
            name: pool.utf8(r.u16()?)?.to_owned(),
            signature: pool.utf8(r.u16()?)?.to_owned(),
            index: r.u16()?,
        })
    })
}

fn variables(r: &mut Reader, pool: &ConstantPool, label: &str) -> Result<String> {
    let variables = read_variables(r, pool)?;
    let lines = variables.iter().map(|variable| {
        let LocalVariable { start, length, index, name, signature } = variable;
        let kind = type_name(signature, false)?;
        Ok(format!("{label}(startPc = {start}, length = {length}, index = {index}:{kind} {name})"))
    });
    Ok(lines.collect::<Result<Vec<_>>>()?.join("\n"))
}

fn inner_class(r: &mut Reader, pool: &ConstantPool) -> Result<String> {
    let inner = compact(pool.class_name(r.u16()?)?, false);
    let outer = match pool.optional_class_name(r.u16()?)? {
        Some(outer) => format!(" of class {}", compact(outer, false)),
        None => String::new(),
    };
    let name = match r.u16()? {
        0 => "(anonymous)",
        index => pool.utf8(index)?,
    };
    Ok(format!("  {}{name}=class {inner}{outer}", access_prefix(r.u16()?, true)))
}

fn bootstrap_methods(r: &mut Reader, pool: &ConstantPool) -> Result<String> {
    let mut index = 0;
    let methods = r.list(|r| {
        let mut text = compact(&value(pool, r.u16()?)?, false);
        let arguments = r.list(|r| value(pool, r.u16()?))?;
        if !arguments.is_empty() {
            text += "\nMethod Arguments:";
        }
        for (index, argument) in arguments.iter().enumerate() {
            text += &format!("\n  {index}: {argument}");
        }
        let start = format!("  {index}: ");
        index += 1;
        let indented = text.replace("\r\n", "\n").replace('\n', &format!("\n{}", " ".repeat(start.len())));
        Ok(start + &indented)
    })?;
    Ok(listed("BootstrapMethods", methods))
}

fn component<'a>(r: &mut Reader<'a>, pool: &'a ConstantPool) -> Result<String> {
    let (name, descriptor) = (pool.utf8(r.u16()?)?, pool.utf8(r.u16()?)?);
    let attributes = read_attributes(r, pool)?;
    let lines = attributes.iter().map(|attribute| Ok(format!("\n  {}", text(attribute, pool)?)));
    let lines = lines.collect::<Result<String>>()?;
    Ok(format!("RecordComponentInfo({name},{descriptor},{}):{lines}", attributes.len()))
}
