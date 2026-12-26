//! Port of the file format of `PropertyDatabase`: a line for each field or method.

use super::members::MemberId;
use super::Classes;
use crate::classfile::{Member, MemberRef};
use crate::java::compare_strings;

const ACC_STATIC: u16 = 0x0008;
/// The visibility and `static`; the other flags are not stored.
const STORED_FLAGS: u16 = 0x000F;

/// `PropertyDatabase.read`. `None` stands for a line that the original does not accept.
pub fn read_properties(text: &str) -> impl Iterator<Item = Option<(MemberId, &str)>> {
    let lines = text.lines().map(str::trim).filter(|line| !line.is_empty());
    lines.map(|line| {
        let (member, property) = line.split_once('|')?;
        let mut parts = member.split(',');
        let (class, name) = (parts.next()?, parts.next()?);
        let (descriptor, access) = (parts.next()?, parts.next()?);
        if parts.next().is_some() {
            return None;
        }
        let is_static = access.parse::<i32>().ok()? & i32::from(ACC_STATIC) != 0;
        let class = class.replace('.', "/");
        let member = MemberRef { class: &class, name, descriptor };
        Some((MemberId::declared(member, is_static), property))
    })
}

/// `PropertyDatabase.write`, which leaves out what is not in application classes.
pub fn write_properties(
    properties: impl IntoIterator<Item = (MemberId, String)>,
    classes: &Classes,
) -> String {
    let properties = properties.into_iter().filter(|(id, _)| classes.is_app_class(&id.class));
    let mut properties: Vec<_> = properties.collect();
    properties.sort_by(|(a, _), (b, _)| {
        compare_strings(&a.class, &b.class)
            .then_with(|| compare_strings(&a.name, &b.name))
            .then_with(|| compare_strings(&a.descriptor, &b.descriptor))
            .then(a.is_static.cmp(&b.is_static))
    });
    let line = |(id, property): &(MemberId, String)| {
        let access = access(id, classes) & STORED_FLAGS;
        let MemberId { class, name, descriptor, .. } = id;
        format!("{},{name},{descriptor},{access}|{property}\n", class.replace('/', "."))
    };
    properties.iter().map(line).collect()
}

fn access(id: &MemberId, classes: &Classes) -> u16 {
    let declared = classes.get(&id.class).ok().and_then(|class| {
        let find = |members: &[Member]| id.find_in(members).map(|member| member.access);
        find(&class.methods).or_else(|| find(&class.fields))
    });
    declared.unwrap_or(if id.is_static { ACC_STATIC } else { 0 })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_lines() {
        let text = "a.B,m,(I)V,9|3\n\n a.B,f,La/C;,2|La/D;,La/E; \nbroken\n";
        let read: Vec<_> = read_properties(text).collect();
        let (method, bits) = read[0].as_ref().unwrap();
        assert_eq!((method.class.as_str(), method.is_static, *bits), ("a/B", true, "3"));
        assert_eq!(read[1].as_ref().unwrap().1, "La/D;,La/E;");
        assert!(read[2].is_none());
    }
}
