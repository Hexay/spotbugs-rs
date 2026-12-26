//! Port of `InefficientInitializationInsideLoop`: calls in a loop that could be made once before it.

use std::collections::BTreeMap;

use super::context::ClassContext;
use super::method_context::MethodContext;
use crate::bugs::{
    BugAnnotation, BugInstance, BugReporter, StringAnnotation, LOW_PRIORITY, NORMAL_PRIORITY,
};
use crate::classfile::instructions::op;
use crate::classfile::reader::Result;
use crate::classfile::MemberRef;
use crate::stack::{argument_count, At, OpcodeStack};

const CONNECTION: &str = "java/sql/Connection";
const PATTERN: &str = "java/util/regex/Pattern";
const STRING: &str = "java/lang/String";
const GET_LENGTH: (&str, &str, &str) = ("org/w3c/dom/NodeList", "getLength", "()I");
const PATTERN_COMPILE: [(&str, &str, &str); 2] = [
    (PATTERN, "compile", "(Ljava/lang/String;)Ljava/util/regex/Pattern;"),
    (PATTERN, "compile", "(Ljava/lang/String;I)Ljava/util/regex/Pattern;"),
];
const PATTERN_MATCHES: (&str, &str, &str) =
    (PATTERN, "matches", "(Ljava/lang/String;Ljava/lang/CharSequence;)Z");
const STRING_METHODS: [(&str, &str, &str); 5] = [
    (STRING, "matches", "(Ljava/lang/String;)Z"),
    (STRING, "replaceAll", "(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;"),
    (STRING, "replaceFirst", "(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;"),
    (STRING, "split", "(Ljava/lang/String;)[Ljava/lang/String;"),
    (STRING, "split", "(Ljava/lang/String;I)[Ljava/lang/String;"),
];

struct Call {
    bug: BugInstance,
    /// Where the object was made that the method is called on.
    receiver_pc: Option<i32>,
}

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    if !class.mentions_method(&[GET_LENGTH, PATTERN_MATCHES])
        && !class.mentions_method(&PATTERN_COMPILE)
        && !class.mentions_method(&STRING_METHODS)
        && !class.class.constants.mentions_class(CONNECTION)
    {
        return Ok(());
    }
    for method in class.methods_with_code() {
        let mut calls = BTreeMap::new();
        let mut skips = BTreeMap::new();
        let mut scan = method.stack_scan();
        while let Some(at) = scan.next()? {
            let pc = at.pc();
            if matches!(at.opcode(), op::INVOKEVIRTUAL..=op::INVOKEINTERFACE) {
                if let Some(call) = check_call(&method, &at, &scan.stack)? {
                    calls.insert(pc, call);
                }
                continue;
            }
            let Ok(target) = at.branch_target() else { continue };
            if target > pc {
                skips.insert(pc, target);
            } else if target < pc {
                report_loop(target, pc, &calls, &skips, bugs);
            }
        }
    }
    Ok(())
}

fn report_loop(
    start: i32,
    end: i32,
    calls: &BTreeMap<i32, Call>,
    skips: &BTreeMap<i32, i32>,
    bugs: &mut BugReporter,
) {
    for (pc, call) in calls.range(start..) {
        let is_new_each_time = call.receiver_pc.is_some_and(|made| start < made && made < end);
        let is_conditional = skips.range(start..*pc).any(|(_, to)| pc < to && *to < end);
        if is_new_each_time || is_conditional {
            return;
        }
        bugs.report(call.bug.clone());
    }
}

fn check_call(method: &MethodContext, at: &At, stack: &OpcodeStack) -> Result<Option<Call>> {
    let called = method.class.class.constants.member(at.instruction.index())?;
    let descriptor = (called.class, called.name, called.descriptor);
    let kind = match at.opcode() {
        op::INVOKEINTERFACE
            if called.class == CONNECTION
                && called.name == "prepareStatement"
                && has_constant_arguments(called, stack) =>
        {
            "IIL_PREPARE_STATEMENT_IN_LOOP"
        }
        op::INVOKEINTERFACE if descriptor == GET_LENGTH && is_element_list(stack) => {
            "IIL_ELEMENTS_GET_LENGTH_IN_LOOP"
        }
        op::INVOKESTATIC
            if PATTERN_COMPILE.contains(&descriptor) && has_constant_arguments(called, stack) =>
        {
            "IIL_PATTERN_COMPILE_IN_LOOP"
        }
        op::INVOKESTATIC if descriptor == PATTERN_MATCHES => "IIL_PATTERN_COMPILE_IN_LOOP_INDIRECT",
        op::INVOKEVIRTUAL if STRING_METHODS.contains(&descriptor) => {
            "IIL_PATTERN_COMPILE_IN_LOOP_INDIRECT"
        }
        _ => return Ok(None),
    };
    let is_indirect = kind.ends_with("INDIRECT");
    let uses_pattern = is_indirect || at.opcode() == op::INVOKESTATIC;
    let regex = first_argument(called, stack).filter(|_| uses_pattern);
    let is_fast = |regex: &String| called.name == "split" && is_fast_path(regex);
    if is_indirect && regex.as_ref().map_or(true, is_fast) {
        return Ok(None);
    }
    let priority = if is_indirect { LOW_PRIORITY } else { NORMAL_PRIORITY };
    let mut bug = method.bug_at(kind, priority, at.instruction.pc);
    bug.annotations.push(method.called_method(at, stack)?);
    if let Some(regex) = regex {
        let regex = BugAnnotation::string_with_role(&regex, StringAnnotation::REGEX_ROLE);
        bug.annotations.push(regex);
    }
    let receiver_pc = (descriptor == GET_LENGTH).then(|| stack.item(0).borrow().pc);
    Ok(Some(Call { bug, receiver_pc }))
}

fn has_constant_arguments(called: MemberRef, stack: &OpcodeStack) -> bool {
    (0..argument_count(called.descriptor)).all(|i| stack.item(i).borrow().constant.is_some())
}

fn first_argument(called: MemberRef, stack: &OpcodeStack) -> Option<String> {
    let first = stack.item(argument_count(called.descriptor).checked_sub(1)?);
    let constant = first.borrow().constant.as_ref().map(ToString::to_string);
    constant
}

fn is_element_list(stack: &OpcodeStack) -> bool {
    stack.item(0).borrow().returned_by().is_some_and(|method| {
        method.class.starts_with("org/w3c/dom/") && method.name.starts_with("getElementsByTagName")
    })
}

/// `String.split` does not use regular expressions for a single character.
fn is_fast_path(regex: &str) -> bool {
    let mut chars = regex.chars();
    let separator = match (chars.next(), chars.next(), chars.next()) {
        (Some(c), None, None) if !".$|()[{^?*+\\".contains(c) => c,
        (Some('\\'), Some(c), None) if !c.is_ascii_alphanumeric() => c,
        _ => return false,
    };
    u32::from(separator) <= 0xFFFF
}
