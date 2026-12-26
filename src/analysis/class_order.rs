//! Detectors see called classes before their callers, and some do the same with methods.

use std::collections::{HashMap, HashSet};

use super::topological_sort::topological_sort;
use crate::classfile::instructions::{op, Instruction, Instructions};
use crate::classfile::reader::Result;
use crate::classfile::{ClassFile, Member, MemberRef};
use crate::java::{string_hash, JavaHash};

const ACC_STATIC: u16 = 0x0008;

/// `called` returns the classes that a class calls.
pub fn sort_by_call_graph<E>(
    names: &[String],
    mut called: impl FnMut(&str) -> std::result::Result<HashSet<String>, E>,
) -> std::result::Result<Vec<String>, E> {
    let indexes: HashMap<&str, usize> =
        names.iter().enumerate().map(|(index, name)| (name.as_str(), index)).collect();
    let mut calls = Vec::with_capacity(names.len());
    for name in names {
        let called = called(name)?;
        calls.push(called.iter().filter_map(|name| indexes.get(name.as_str()).copied()).collect());
    }
    let order = topological_sort(names, calls, |_| 0);
    Ok(order.into_iter().map(|index| names[index].clone()).collect())
}

/// `XClass.getCalledClassDescriptors`: only counts calls that involve objects.
pub fn called_classes(class: &ClassFile) -> Result<HashSet<String>> {
    let mut called = HashSet::new();
    for method in &class.methods {
        for call in calls_in(class, method) {
            let (opcode, method) = call?;
            let has_object = method.descriptor.contains(['[', 'L']);
            if opcode != op::INVOKEINTERFACE && has_object && method.class != class.name {
                called.insert(method.class.to_owned());
            }
        }
    }
    Ok(called)
}

/// `MethodDescriptor.hashCode`
#[derive(Clone, PartialEq, Eq)]
struct MethodKey<'c> {
    class: &'c str,
    name: &'c str,
    descriptor: &'c str,
    is_static: bool,
}

impl JavaHash for MethodKey<'_> {
    fn java_hash(&self) -> i32 {
        let combine = |hashes: &[i32]| {
            hashes.iter().fold(1i32, |all, hash| all.wrapping_mul(31).wrapping_add(*hash))
        };
        let signature = combine(&[string_hash(self.name), string_hash(self.descriptor)]);
        let is_static = if self.is_static { 1231 } else { 1237 };
        combine(&[string_hash(self.class), signature, is_static])
    }
}

/// `ClassContext.getMethodsInCallOrder`
pub fn methods_in_call_order<'c>(class: &'c ClassFile) -> Result<Vec<&'c Member>> {
    let key = |method: &'c Member| MethodKey {
        class: &class.name,
        name: &method.name,
        descriptor: &method.descriptor,
        is_static: method.access & ACC_STATIC != 0,
    };
    let keys: Vec<_> = class.methods.iter().map(key).collect();
    let mut calls = Vec::with_capacity(keys.len());
    let mut counts = Vec::with_capacity(keys.len());
    for method in &class.methods {
        let mut called = HashSet::new();
        let mut count = 0;
        for call in calls_in(class, method) {
            let (opcode, MemberRef { class, name, descriptor }) = call?;
            let is_static = opcode == op::INVOKESTATIC;
            let key = MethodKey { class, name, descriptor, is_static };
            called.extend(keys.iter().position(|known| *known == key));
            count += 1;
        }
        calls.push(called);
        counts.push(if count > 1 { count + 11 } else { count });
    }
    let order = topological_sort(&keys, calls, |index| counts[index]);
    Ok(order.into_iter().map(|index| &class.methods[index]).collect())
}

fn calls_in<'c>(
    class: &'c ClassFile,
    method: &'c Member,
) -> impl Iterator<Item = Result<(u8, MemberRef<'c>)>> {
    let is_call = |instruction: &Result<Instruction>| {
        instruction.as_ref().map_or(true, |instruction| {
            matches!(instruction.opcode, op::INVOKEVIRTUAL..=op::INVOKEINTERFACE)
        })
    };
    let code = method.code().into_iter();
    let instructions = code.flat_map(|code| Instructions::new(&code.bytecode)).filter(is_call);
    instructions.map(|instruction| {
        let instruction = instruction?;
        Ok((instruction.opcode, class.constants.member(instruction.index())?))
    })
}
