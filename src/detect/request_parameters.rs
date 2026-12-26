//! Port of `CrossSiteScripting`: parameters of HTTP requests that get into responses, cookies or
//! file names.

use std::collections::HashMap;

use super::context::ClassContext;
use super::method_context::MethodContext;
use super::string_passthru::LinkedMethods;
use crate::analysis::MemberId;
use crate::bugs::{
    BugAccumulator, BugAnnotation, BugInstance, BugReporter, SourceLine, StringAnnotation,
    HIGH_PRIORITY, NORMAL_PRIORITY,
};
use crate::classfile::descriptor::argument_count;
use crate::classfile::instructions::op;
use crate::classfile::reader::Result;
use crate::classfile::MemberRef;
use crate::stack::{At, Constant, Item, ItemRef, OpcodeStack, StackScan};

#[derive(Default)]
pub struct RequestParameters {
    file_names: Option<LinkedMethods>,
    found: BugAccumulator,
    /// What the method put into its session.
    attributes: HashMap<String, ItemRef>,
}

/// A bug and the value that it is about.
type Taint = (BugInstance, ItemRef);

pub fn visit(
    this: &mut RequestParameters,
    class: &ClassContext,
    bugs: &mut BugReporter,
) -> Result<()> {
    for method in class.methods_with_code() {
        if !this.visit_method(&method, bugs)? {
            // TODO: log the error. The original forgets the rest of the class, but keeps its bugs.
            return Ok(());
        }
        this.attributes.clear();
        std::mem::take(&mut this.found).report(bugs);
    }
    Ok(())
}

impl RequestParameters {
    /// The result is false if the original fails.
    fn visit_method(&mut self, method: &MethodContext, bugs: &mut BugReporter) -> Result<bool> {
        let Self { file_names, found, attributes } = self;
        let file_names = &*file_names
            .get_or_insert_with(|| method.class.shared.string_passthru.file_name_methods());
        let mut scan = method.stack_scan();
        let mut is_plain_text = false;
        let mut read_attribute: Option<ItemRef> = None;
        while let Some(at) = scan.next()? {
            let previous = read_attribute.take();
            if let Some(tainted) = previous.as_ref().filter(|item| is_tainted(item)) {
                scan.stack.set_top(tainted.clone());
            }
            if !matches!(at.opcode(), op::INVOKEVIRTUAL..=op::INVOKEINTERFACE) {
                continue;
            }
            let called = method.class.class.constants.member(at.instruction.index())?;
            let mut taints = tainted_file_names(method, file_names, &at, called, &scan)?;
            let top = scan.stack.item(0);
            match at.opcode() {
                op::INVOKESPECIAL => taints.extend(tainted_cookie(method, called, &scan.stack)),
                op::INVOKEINTERFACE => match servlet_class(called.class, "http/") {
                    Some("HttpServletResponse") if called.name == "setContentType" => {
                        is_plain_text |= string_constant(&top).as_deref() == Some("text/plain");
                    }
                    Some("HttpSession") if called.name == "setAttribute" => {
                        if let Some(name) = string_constant(&scan.stack.item(1)) {
                            attributes.insert(name, top);
                        }
                    }
                    Some("HttpSession") if called.name == "getAttribute" => {
                        let name = string_constant(&top);
                        read_attribute = name.and_then(|name| attributes.get(&name).cloned());
                    }
                    Some("HttpServletResponse") => {
                        taints.extend(tainted_response(method, called, top));
                    }
                    _ => {}
                },
                op::INVOKEVIRTUAL if !is_plain_text => {
                    taints.extend(tainted_output(method, called, previous, &scan.stack));
                }
                _ => {}
            }
            let pc = at.instruction.pc;
            for (bug, item) in taints {
                if !item.borrow().is_tainted() {
                    return Ok(false);
                }
                let bug = with_origin(method, bug, &item.borrow(), pc);
                found.add(bug, method.accumulated_line_at(pc), bugs);
            }
        }
        Ok(true)
    }
}

/// `annotateAndReport`
fn with_origin(
    method: &MethodContext,
    mut bug: BugInstance,
    item: &Item,
    pc: usize,
) -> BugInstance {
    if let Some(injection) = &item.injection {
        let is_word =
            |name: &&str| !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric());
        if let Some(name) = injection.parameter.as_deref().filter(is_word) {
            let role = StringAnnotation::PARAMETER_NAME_ROLE;
            bug.annotations.push(BugAnnotation::string_with_role(name, role));
        }
        if let Ok(origin) = usize::try_from(injection.pc) {
            let source = method.source_line_at(origin);
            if source.lines.0 != method.source_line_at(pc).lines.0 {
                let role = SourceLine::GENERATED_AT_ROLE;
                bug.annotations.push(BugAnnotation::SourceLine(SourceLine { role, ..source }));
            }
        }
    }
    bug.annotations.extend(method.optional_local(item, pc));
    bug
}

fn tainted_file_names(
    method: &MethodContext,
    file_names: &LinkedMethods,
    at: &At,
    called: MemberRef,
    scan: &StackScan,
) -> Result<Vec<Taint>> {
    let id = MemberId::unresolved(called, at.opcode() == op::INVOKESTATIC);
    let last = argument_count(called.descriptor).saturating_sub(1);
    let mut taints = Vec::new();
    for index in file_names.get(&id).into_iter().flatten() {
        let path = scan.stack.item(last - index);
        if !is_tainted(&path) {
            continue;
        }
        let is_absolute = taint_priority(&path.borrow()) == HIGH_PRIORITY;
        let kind =
            if is_absolute { "PT_ABSOLUTE_PATH_TRAVERSAL" } else { "PT_RELATIVE_PATH_TRAVERSAL" };
        let mut bug = method.bug(kind, NORMAL_PRIORITY);
        bug.annotations.push(method.called_method(at, &scan.stack)?);
        taints.push((bug, path));
    }
    Ok(taints)
}

fn tainted_cookie(
    method: &MethodContext,
    called: MemberRef,
    stack: &OpcodeStack,
) -> Option<Taint> {
    if servlet_class(called.class, "http/") != Some("Cookie")
        || (called.name, called.descriptor) != ("<init>", "(Ljava/lang/String;Ljava/lang/String;)V")
    {
        return None;
    }
    let [value, name] = [0, 1].map(|depth| stack.item(depth));
    let priority = taint_priority(&value.borrow()).min(taint_priority(&name.borrow()));
    let tainted = [value, name].into_iter().find(is_tainted)?;
    Some((method.bug("HRS_REQUEST_PARAMETER_TO_COOKIE", priority), tainted))
}

fn tainted_response(method: &MethodContext, called: MemberRef, text: ItemRef) -> Option<Taint> {
    if !(called.name.starts_with("send") || called.name.ends_with("Header"))
        || !called.descriptor.ends_with("Ljava/lang/String;)V")
        || !is_tainted(&text)
    {
        return None;
    }
    let kind = match called.name {
        "sendError" => "XSS_REQUEST_PARAMETER_TO_SEND_ERROR",
        _ => "HRS_REQUEST_PARAMETER_TO_HTTP_HEADER",
    };
    let priority = taint_priority(&text.borrow());
    Some((method.bug(kind, priority), text))
}

/// `attribute` is what the previous instruction read from the session.
fn tainted_output(
    method: &MethodContext,
    called: MemberRef,
    attribute: Option<ItemRef>,
    stack: &OpcodeStack,
) -> Option<Taint> {
    if !matches!(called.descriptor, "(Ljava/lang/Object;)V" | "(Ljava/lang/String;)V") {
        return None;
    }
    let text = stack.item(0);
    let attribute = attribute.filter(is_tainted);
    let is_print = called.name.starts_with("print");
    if servlet_class(called.class, "jsp/") == Some("JspWriter") {
        if !is_print && called.name != "write" {
            return None;
        }
        let kind = "XSS_REQUEST_PARAMETER_TO_JSP_WRITER";
        if is_tainted(&text) {
            let priority = taint_priority(&text.borrow());
            return Some((method.bug(kind, priority), text));
        }
        return attribute.map(|attribute| (method.bug(kind, NORMAL_PRIORITY), attribute));
    }
    let is_writer = called.class.starts_with("java/io/") && called.class.ends_with("Writer");
    if !is_writer
        || !is_print && !called.name.starts_with("write")
        || !stack.item(1).borrow().is_servlet_writer()
    {
        return None;
    }
    let kind = "XSS_REQUEST_PARAMETER_TO_SERVLET_WRITER";
    let priority = match is_tainted(&text) {
        true => taint_priority(&text.borrow()),
        // The original then fails, because it asks the text for the parameter.
        false => attribute.map(|_| NORMAL_PRIORITY)?,
    };
    Some((method.bug(kind, priority), text))
}

/// The name of a class below `javax.servlet` or `jakarta.servlet`.
fn servlet_class<'a>(class: &'a str, package: &str) -> Option<&'a str> {
    let name = class.strip_prefix("javax/servlet/").or(class.strip_prefix("jakarta/servlet/"))?;
    name.strip_prefix(package)
}

fn string_constant(item: &ItemRef) -> Option<String> {
    match &item.borrow().constant {
        Some(Constant::String(text)) => Some(text.to_string()),
        _ => None,
    }
}

fn is_tainted(item: &ItemRef) -> bool {
    item.borrow().is_tainted()
}

fn taint_priority(item: &Item) -> i32 {
    let is_direct = item.returned_by().is_some_and(|method| {
        method.name == "getParameter"
            && servlet_class(&method.class, "http/") == Some("HttpServletRequest")
    });
    if is_direct { HIGH_PRIORITY } else { NORMAL_PRIORITY }
}
