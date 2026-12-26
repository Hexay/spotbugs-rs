use super::{Findings, Id, Methods, MethodsByField, Uses};
use crate::analysis::MemberId;
use crate::bugs::{
    BugAnnotation, BugInstance, BugReporter, FieldAnnotation, MethodAnnotation, LOW_PRIORITY,
    NORMAL_PRIORITY,
};
use crate::detect::context::ClassContext;

const METHOD_ROLE: &str = MethodAnnotation::DEFAULT_ROLE;

struct Reporter<'a, 'c, 'b> {
    findings: &'a Findings,
    class: &'a ClassContext<'c>,
    bugs: &'b mut BugReporter,
}

/// `visitAfter(JavaClass)`
pub fn report(findings: &Findings, class: &ClassContext, bugs: &mut BugReporter) {
    let mut reporter = Reporter { findings, class, bugs };
    if !findings.exposing_methods.is_empty() {
        let message = describe(&findings.exposing_methods);
        for method in findings.synchronized_methods.keys() {
            let kind = "USO_UNSAFE_METHOD_SYNCHRONIZATION";
            let mut bug = class.bug(kind, NORMAL_PRIORITY);
            let method = class.known_method(method, METHOD_ROLE);
            bug.annotations.extend([method, BugAnnotation::string(&message)]);
            reporter.bugs.report(bug);
        }
    }
    reporter.report_declared_locks();
    reporter.report_inherited_locks();
    reporter.report_exposed_locks();
    reporter.report_collections(
        &findings.declared_collection_locks,
        &[&findings.collection_accessors],
    );
    reporter.report_collections(
        &findings.inherited_collection_locks,
        &[&findings.collection_accessors, &findings.inherited_collection_accessors],
    );
}

impl Reporter<'_, '_, '_> {
    fn report_declared_locks(&mut self) {
        let Findings { accessors, users_of_open_locks, users_of_inheritable_locks, .. } =
            self.findings;
        for (lock, user) in self.findings.declared_locks.iter() {
            if let Some(accessors) = accessors.get(lock) {
                self.report_accessible(lock, accessors, user);
            } else if let Some(users) = users_of_inheritable_locks.get(lock) {
                let kind = "USO_UNSAFE_INHERITABLE_OBJECT_SYNCHRONIZATION";
                self.report_users(kind, LOW_PRIORITY, lock, users, None);
            } else if let Some(users) = users_of_open_locks.get(lock) {
                self.report_open(lock, users);
            }
        }
    }

    fn report_inherited_locks(&mut self) {
        let Findings { accessors, inherited_accessors, users_of_open_locks, .. } = self.findings;
        for (lock, user) in self.findings.inherited_locks.iter() {
            if let Some(accessors) = accessors.get(lock).or_else(|| inherited_accessors.get(lock)) {
                self.report_accessible(lock, accessors, user);
            } else if let Some(users) = users_of_open_locks.get(lock) {
                self.report_open(lock, users);
            }
        }
    }

    fn report_exposed_locks(&mut self) {
        for (lock, users) in self.findings.inherited_lock_users.iter() {
            if let Some(exposing) = self.findings.exposing_inherited.get(lock) {
                let kind = "USO_UNSAFE_EXPOSED_OBJECT_SYNCHRONIZATION";
                self.report_users(kind, NORMAL_PRIORITY, lock, users, Some(&describe(exposing)));
            }
        }
    }

    fn report_accessible(&mut self, lock: &Id, accessors: &Methods, user: &Id) {
        let kind = "USO_UNSAFE_ACCESSIBLE_OBJECT_SYNCHRONIZATION";
        let mut bug = self.lock_bug(kind, NORMAL_PRIORITY, user, lock);
        bug.annotations.push(BugAnnotation::string(&describe(accessors)));
        self.bugs.report(bug);
    }

    fn report_open(&mut self, lock: &Id, users: &Methods) {
        self.report_users("USO_UNSAFE_OBJECT_SYNCHRONIZATION", NORMAL_PRIORITY, lock, users, None);
    }

    fn report_users(
        &mut self,
        kind: &str,
        priority: i32,
        lock: &Id,
        users: &Methods,
        message: Option<&str>,
    ) {
        for user in users.keys() {
            let mut bug = self.lock_bug(kind, priority, user, lock);
            bug.annotations.extend(message.map(BugAnnotation::string));
            self.bugs.report(bug);
        }
    }

    fn lock_bug(&self, kind: &str, priority: i32, user: &MemberId, lock: &MemberId) -> BugInstance {
        let mut bug = self.class.bug(kind, priority);
        bug.annotations
            .extend([self.class.known_method(user, METHOD_ROLE), self.class.known_field(lock)]);
        bug
    }

    fn report_collections(&mut self, locks: &Uses, accessors: &[&MethodsByField]) {
        for (lock, uses) in locks.iter() {
            for collection in self.findings.backing.of(lock) {
                let accessors = accessors.iter().find_map(|methods| methods.get(collection));
                // The original looks for the inherited locks among the declared ones here.
                let is_declared = self.findings.declared_collection_locks.contains_key(lock);
                let kind = if accessors.is_some() {
                    "USBC_UNSAFE_SYNCHRONIZATION_WITH_ACCESSIBLE_BACKING_COLLECTION"
                } else if is_declared && self.findings.inheritable_collections.contains(collection)
                {
                    "USBC_UNSAFE_SYNCHRONIZATION_WITH_INHERITABLE_BACKING_COLLECTION"
                } else if is_declared && self.findings.open_collections.contains(collection) {
                    "USBC_UNSAFE_SYNCHRONIZATION_WITH_BACKING_COLLECTION"
                } else {
                    continue;
                };
                for (method, line) in uses {
                    let mut bug = self.lock_bug(kind, NORMAL_PRIORITY, method, lock);
                    let role = FieldAnnotation::DEFAULT_ROLE;
                    let collection = self.class.loaded_field(collection);
                    bug.annotations.extend([
                        BugAnnotation::Field(FieldAnnotation { role, ..collection }),
                        BugAnnotation::SourceLine(line.clone()),
                    ]);
                    let message = accessors.map(|accessors| describe(accessors));
                    bug.annotations.extend(message.as_deref().map(BugAnnotation::string));
                    self.bugs.report(bug);
                }
            }
        }
    }
}

/// `buildMethodsMessage`
fn describe(methods: &Methods) -> String {
    let mut methods: Vec<_> = methods.keys().collect();
    methods.sort_by(|a, b| a.name.encode_utf16().cmp(b.name.encode_utf16()));
    methods.into_iter().map(|method| method.to_string()).collect::<Vec<_>>().join(",\n")
}
