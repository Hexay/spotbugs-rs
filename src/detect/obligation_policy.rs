//! Port of `BuildObligationPolicyDatabase`: which methods create or close streams and the like.

use super::context::{ClassContext, ACC_STATIC};
use crate::analysis::{Action, MemberId, Obligations, Program};
use crate::bugs::BugReporter;
use crate::classfile::descriptor::return_type;
use crate::classfile::reader::Result;
use crate::classfile::{Member, MemberRef};
use crate::nullness::annotated::{of_method, of_parameter, Annotations};
use crate::types::Type;

const CLEANUP: &str = "edu/umd/cs/findbugs/annotations/CleanupObligation";
const CREATES: &str = "edu/umd/cs/findbugs/annotations/CreatesObligation";
const DISCHARGES: &str = "edu/umd/cs/findbugs/annotations/DischargesObligation";
const WILL_CLOSE: &str = "javax/annotation/WillClose";
const WILL_NOT_CLOSE: &str = "javax/annotation/WillNotClose";
const WILL_CLOSE_WHEN_CLOSED: &str = "javax/annotation/WillCloseWhenClosed";

/// Set by the first class.
pub type Policy = Option<Obligations>;

pub fn visit(policy: &mut Policy, class: &ClassContext, _: &mut BugReporter) -> Result<()> {
    let shared = class.shared;
    let policy = policy.get_or_insert_with(|| Obligations::new(annotated_classes(shared.program)));
    policy.catch_up(&shared.classes, &shared.stack.members);
    let own = policy.of_type(&shared.classes, &Type::of_class(&class.class.name)).unwrap_or(None);
    for method in &class.class.methods {
        let id = MemberId::declared(
            MemberRef {
                class: &class.class.name,
                name: &method.name,
                descriptor: &method.descriptor,
            },
            method.access & ACC_STATIC != 0,
        );
        if let Some(own) = own {
            let annotations = of_method(class.class, method);
            if has(&annotations, CREATES) {
                policy.add_for_method(&id, Action::Add(own));
            }
            if has(&annotations, DISCHARGES) {
                policy.add_for_method(&id, Action::Delete(own));
            }
        }
        add_for_parameters(policy, class, method, &id);
    }
    Ok(())
}

/// `addObligations`. Policies of all strengths are used alike.
fn add_for_parameters(policy: &Obligations, class: &ClassContext, method: &Member, id: &MemberId) {
    let classes = &class.shared.classes;
    let may_close =
        id.is_static || id.name == "<init>" || id.name.to_lowercase().contains("close");
    let parameters = policy.of_parameters(classes, &id.descriptor);
    for (index, consumed) in parameters.into_iter().enumerate() {
        let Some(consumed) = consumed else { continue };
        let annotations = of_parameter(class.class, method, index);
        if has(&annotations, WILL_CLOSE_WHEN_CLOSED) {
            let created = match id.name.as_str() {
                "<init>" => Type::of_class(&id.class),
                _ => Type::from_descriptor(return_type(&id.descriptor)),
            };
            if let Ok(Some(created)) = policy.of_type(classes, &created) {
                policy.add_for_method(id, Action::Delete(consumed));
                policy.add_for_method(id, Action::Add(created));
            }
        } else if has(&annotations, WILL_CLOSE)
            || may_close && !has(&annotations, WILL_NOT_CLOSE)
        {
            policy.add_for_method(id, Action::Delete(consumed));
        }
    }
}

fn has(annotations: &Annotations, name: &str) -> bool {
    annotations.keys().any(|known| known == name)
}

/// `scanForResourceTypes`, as dotted names.
fn annotated_classes(program: &Program) -> Vec<String> {
    let wanted = format!("L{CLEANUP};");
    let is_annotated = |name: &String| {
        let bytes = program.path.class_bytes(name).ok().flatten();
        // Few classes have the annotation, so the others need not be parsed.
        bytes.is_some_and(|bytes| bytes.windows(wanted.len()).any(|w| w == wanted.as_bytes()))
            && program.path.parse_class(name).ok().flatten().is_some_and(|class| {
                has(&crate::nullness::annotated::declared_on(&class, &class.attributes), CLEANUP)
            })
    };
    let found = program.referenced.iter().filter(|name| is_annotated(name));
    found.map(|name| name.replace('/', ".")).collect()
}
