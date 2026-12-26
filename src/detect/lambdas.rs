//! Port of `BootstrapMethodsUtil`: the methods behind an `invokedynamic`.

use crate::classfile::instructions::{op, Instructions};
use crate::classfile::{Attribute, ClassFile, Constant, Member, MemberRef};

/// Names and descriptors of the lambda bodies that a method creates, directly or nested.
pub fn lambdas_owned_by(class: &ClassFile, method: &Member) -> Vec<(String, String)> {
    let mut found: Vec<(String, String)> = Vec::new();
    let mut work = vec![method];
    while let Some(method) = work.pop() {
        for lambda in directly_referenced(class, method) {
            if !found.contains(&lambda) {
                let is_body = |m: &&Member| m.name == lambda.0 && m.descriptor == lambda.1;
                work.extend(class.methods.iter().filter(is_body));
                found.push(lambda);
            }
        }
    }
    found
}

fn directly_referenced(class: &ClassFile, method: &Member) -> Vec<(String, String)> {
    let Some(code) = method.code() else { return Vec::new() };
    let instructions: Result<Vec<_>, _> = Instructions::new(&code.bytecode).collect();
    let calls = instructions.unwrap_or_default().into_iter();
    calls
        .filter(|i| i.opcode == op::INVOKEDYNAMIC)
        .flat_map(|i| invoked_targets(class, i.index()))
        .filter(|(target, _)| target.class == class.name && target.name.starts_with("lambda$"))
        .map(|(target, _)| (target.name.to_owned(), target.descriptor.to_owned()))
        .collect()
}

/// `getInvokedMethodTargets`: the methods handed to a bootstrap method, and whether each is static.
pub fn invoked_targets(
    class: &ClassFile,
    call_site: u16,
) -> impl Iterator<Item = (MemberRef<'_>, bool)> {
    let arguments = bootstrap_arguments(class, call_site).iter();
    arguments.filter_map(|argument| handled_method(class, *argument))
}

/// `ConstantInvokeDynamic.getBootstrapMethodAttrIndex` of the constant that an instruction uses.
pub fn bootstrap_index(class: &ClassFile, call_site: u16) -> Option<u16> {
    match class.constants.get(call_site) {
        Ok(Constant::InvokeDynamic { bootstrap, .. }) => Some(*bootstrap),
        _ => None,
    }
}

pub fn bootstrap_methods(class: &ClassFile) -> &[(u16, Vec<u16>)] {
    let methods = class.attributes.iter().find_map(|a| match a {
        Attribute::BootstrapMethods(methods) => Some(methods.as_slice()),
        _ => None,
    });
    methods.unwrap_or_default()
}

/// `BootstrapMethodsUtil.getMethodFromBootstrap`: the method of the same class that a lambda or a
/// method reference runs.
pub fn bootstrap_target(class: &ClassFile, bootstrap: u16) -> Option<&Member> {
    let constants = &class.constants;
    let (_, arguments) = bootstrap_methods(class).get(usize::from(bootstrap))?;
    for argument in arguments {
        let Ok(Constant::MethodHandle { reference, .. }) = constants.get(*argument) else { continue };
        if matches!(constants.get(*reference), Ok(Constant::Fieldref { .. })) {
            continue;
        }
        let Ok(target) = constants.member(*reference) else { continue };
        if target.class != class.name {
            return None;
        }
        let is_target = |m: &&Member| m.name == target.name && m.descriptor == target.descriptor;
        if let Some(method) = class.methods.iter().find(is_target) {
            return Some(method);
        }
    }
    None
}

fn bootstrap_arguments(class: &ClassFile, call_site: u16) -> &[u16] {
    let index = bootstrap_index(class, call_site).map(usize::from);
    let method = index.and_then(|index| bootstrap_methods(class).get(index));
    method.map_or(&[], |(_, arguments)| arguments.as_slice())
}

fn handled_method(class: &ClassFile, handle: u16) -> Option<(MemberRef<'_>, bool)> {
    const INVOKE_STATIC: u8 = 6;
    let Constant::MethodHandle { kind: kind @ 5..=9, reference } =
        class.constants.get(handle).ok()?
    else {
        return None;
    };
    let method = class.constants.member(*reference).ok()?;
    (!method.class.starts_with('[')).then_some((method, *kind == INVOKE_STATIC))
}
