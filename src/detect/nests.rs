//! Port of `NestedAccessUtil`: the classes that can access each other's private members.

use std::rc::Rc;

use super::context::ClassContext;
use crate::analysis::MissingClass;
use crate::bugs::BugReporter;
use crate::classfile::reader::{Reader, Result};
use crate::classfile::{Attribute, ClassFile};

/// `getNestMateClassNames`: also contains the class itself.
pub fn nest_mates(class: &ClassContext, bugs: &BugReporter) -> Result<Vec<String>> {
    let Some(host) = nest_host(class.class)? else {
        return Ok(nest_members(class.class)?.unwrap_or_default());
    };
    let host = bugs.check_class(class.shared.classes.java_class(&host));
    let Some(host) = host else { return Ok(Vec::new()) };
    Ok(nest_members(&host)?.map_or_else(Vec::new, |mut members| {
        members.push(host.name.clone());
        members
    }))
}

/// `getHostClasses`
pub fn nest_hosts(
    class: &ClassContext,
) -> Result<std::result::Result<Vec<Rc<ClassFile>>, MissingClass>> {
    let mut hosts: Vec<Rc<ClassFile>> = Vec::new();
    while let Some(host) = nest_host(hosts.last().map_or(class.class, |host| host))? {
        match class.shared.classes.java_class(&host) {
            Ok(host) => hosts.push(host),
            Err(missing) => return Ok(Err(missing)),
        }
    }
    Ok(Ok(hosts))
}

fn nest_host(class: &ClassFile) -> Result<Option<String>> {
    raw(class, "NestHost").map(|data| read_name(class, &mut Reader::new(data))).transpose()
}

fn nest_members(class: &ClassFile) -> Result<Option<Vec<String>>> {
    let data = raw(class, "NestMembers");
    data.map(|data| Reader::new(data).list(|reader| read_name(class, reader))).transpose()
}

fn read_name(class: &ClassFile, reader: &mut Reader) -> Result<String> {
    Ok(class.constants.class_name(reader.u16()?)?.to_owned())
}

fn raw<'c>(class: &'c ClassFile, attribute: &str) -> Option<&'c [u8]> {
    class.attributes.iter().find_map(|a| match a {
        Attribute::Other { name, data } if name == attribute => Some(data.as_slice()),
        _ => None,
    })
}
