//! Ports of `ObligationFactory` and `ObligationPolicyDatabase`: the types whose objects have to be
//! closed, and which methods create or close them.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use super::classes::Lookup;
use super::{Classes, MemberId, Members};
use crate::classfile::descriptor::argument_types;
use crate::java::JavaHashMap;
use crate::types::Type;

const ACC_STATIC_FLAG: u32 = 0x0008;

pub const RESULT_SET: &str = "java.sql.ResultSet";
pub const STATEMENT: &str = "java.sql.Statement";

/// `Class,method,descriptor,flags|action,strength,type`
const LISTED: &str = include_str!("../../resources/obligationPolicy.db");

/// The number of an obligation, in the order in which they became known.
pub type Obligation = usize;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Add(Obligation),
    Delete(Obligation),
    Clear,
}

enum Signature {
    Any,
    Exact(String),
    Ending(&'static str),
}

/// `MatchMethodEntry`
struct Entry {
    receiver: Type,
    signature: Signature,
    is_static: bool,
    actions: Vec<Action>,
}

pub struct Obligations {
    /// Dotted.
    names: Vec<String>,
    /// As the original's `HashMap` iterates over them, which decides if several types fit.
    order: Vec<Obligation>,
    /// By method name.
    entries: RefCell<HashMap<String, Vec<Entry>>>,
    /// How many of the unresolved methods have been looked at.
    seen: Cell<usize>,
}

impl Obligations {
    /// `annotated` are the dotted names of the classes with `@CleanupObligation`.
    pub fn new(annotated: impl IntoIterator<Item = String>) -> Self {
        let mut this = Self {
            names: Vec::new(),
            order: Vec::new(),
            entries: RefCell::default(),
            seen: Cell::new(0),
        };
        this.add_built_in();
        this.add_listed();
        this.names.extend(annotated);
        let mut order = JavaHashMap::new();
        for (id, name) in this.names.iter().enumerate() {
            order.insert(name.clone(), id);
        }
        this.order = order.iter().map(|(_, id)| *id).collect();
        this
    }

    fn add_built_in(&mut self) {
        let add = |name: &str, class: &str, signature, actions| {
            let receiver = Type::of_class(class);
            self.add(name, Entry { receiver, signature, is_static: false, actions });
        };
        let exact = |descriptor: &str| Signature::Exact(descriptor.to_owned());
        for (id, kind) in ["InputStream", "OutputStream", "Reader", "Writer"].iter().enumerate() {
            add("<init>", &format!("java.io.File{kind}"), Signature::Any, vec![Action::Add(id)]);
            add("close", &format!("java.io.{kind}"), exact("()V"), vec![Action::Delete(id)]);
        }
        let (input, output) = (0, 1);
        let resource = "(Ljava/lang/String;)Ljava/io/InputStream;";
        let channel = "()Ljava/nio/channels/FileChannel;";
        let handler = "java.util.logging.StreamHandler";
        add("getResourceAsStream", "java.lang.Class", exact(resource), vec![Action::Add(input)]);
        add(
            "setOutputStream",
            handler,
            exact("(Ljava/io/OutputStream;)V"),
            vec![Action::Delete(output)],
        );
        let (from_file, to_file) = ("java.io.FileInputStream", "java.io.FileOutputStream");
        add("getChannel", to_file, exact(channel), vec![Action::Delete(output)]);
        add("getChannel", from_file, exact(channel), vec![Action::Delete(input)]);

        let (connection, statement, results) = (4, 5, 6);
        const CONNECTION: &str = "java.sql.Connection";
        for (method, class, ending, created) in [
            ("getConnection", "java.sql.DriverManager", ")Ljava/sql/Connection;", connection),
            ("createStatement", CONNECTION, ")Ljava/sql/Statement;", statement),
            ("prepareStatement", CONNECTION, ")Ljava/sql/PreparedStatement;", statement),
            ("prepareCall", CONNECTION, ")Ljava/sql/CallableStatement;", statement),
            ("executeQuery", STATEMENT, ")Ljava/sql/ResultSet;", results),
        ] {
            add(method, class, Signature::Ending(ending), vec![Action::Add(created)]);
        }
        add("close", CONNECTION, exact("()V"), vec![Action::Delete(connection)]);
        let both = vec![Action::Delete(statement), Action::Delete(results)];
        add("close", STATEMENT, exact("()V"), both);
        add("close", RESULT_SET, exact("()V"), vec![Action::Delete(results)]);
        let known = ["java.io.InputStream", "java.io.OutputStream", "java.io.Reader"];
        let known = known.into_iter().chain(["java.io.Writer", CONNECTION, STATEMENT, RESULT_SET]);
        self.names = known.map(str::to_owned).collect();
    }

    fn add_listed(&mut self) {
        for line in LISTED.lines().filter(|line| !line.is_empty()) {
            let parse = || {
                let (method, policy) = line.split_once('|')?;
                let mut method = method.split(',');
                let (class, name) = (method.next()?, method.next()?);
                let (descriptor, flags) = (method.next()?, method.next()?.parse::<u32>().ok()?);
                let mut policy = policy.split(',');
                Some((class, name, descriptor, flags, policy.next()?, policy.nth(1)?))
            };
            let (class, name, descriptor, flags, action, kind) =
                parse().expect("the listed policies are valid");
            let id = self.by_name(kind).unwrap_or_else(|| {
                self.names.push(kind.to_owned());
                self.names.len() - 1
            });
            let action = if action == "ADD" { Action::Add(id) } else { Action::Delete(id) };
            let entry = Entry {
                receiver: Type::of_class(class),
                signature: Signature::Exact(descriptor.to_owned()),
                is_static: flags & ACC_STATIC_FLAG != 0,
                actions: vec![action],
            };
            self.add(name, entry);
        }
    }

    fn add(&self, name: &str, entry: Entry) {
        self.entries.borrow_mut().entry(name.to_owned()).or_default().push(entry);
    }

    /// For a method and those that override it.
    pub fn add_for_method(&self, method: &MemberId, action: Action) {
        let entry = Entry {
            receiver: Type::of_constant(&method.class),
            signature: Signature::Exact(method.descriptor.clone()),
            is_static: method.is_static,
            actions: vec![action],
        };
        self.add(&method.name, entry);
    }

    /// `getMaxObligationTypes`
    pub fn count(&self) -> usize {
        self.names.len()
    }

    pub fn name(&self, id: Obligation) -> &str {
        &self.names[id]
    }

    pub fn by_name(&self, name: &str) -> Option<Obligation> {
        self.names.iter().position(|known| known == name)
    }

    /// `getObligationByType`. A type other than that of an object has none.
    pub fn of_type(&self, classes: &Classes, kind: &Type) -> Lookup<Option<Obligation>> {
        if !kind.is_object() {
            return Ok(None);
        }
        for id in &self.order {
            if classes.is_subtype_of(kind, &Type::of_class(&self.names[*id]))? {
                return Ok(Some(*id));
            }
        }
        Ok(None)
    }

    pub fn of_parameters(&self, classes: &Classes, descriptor: &str) -> Vec<Option<Obligation>> {
        let kinds = argument_types(descriptor).map(Type::from_descriptor);
        kinds.map(|kind| self.of_type(classes, &kind).unwrap_or(None)).collect()
    }

    /// `signatureInvolvesObligations`
    pub fn are_mentioned(&self, signature: &str) -> bool {
        let signature = signature.replace("java/io/File", "java/io/");
        self.names.iter().any(|name| signature.contains(&name.replace('.', "/")))
    }

    /// Adds what `XFactory` guesses about methods that cannot be found. The original does it as
    /// soon as one is looked up, so this has to come before other changes and lookups.
    pub fn catch_up(&self, classes: &Classes, members: &Members) {
        let unresolved = members.unresolved_methods_after(self.seen.get());
        self.seen.set(self.seen.get() + unresolved.len());
        for method in unresolved.iter().filter(|method| !method.class.starts_with("java")) {
            let MemberId { name, descriptor, is_static, .. } = &**method;
            let may_close = *is_static
                || name == "<init>"
                || name.starts_with("access$")
                || name.to_lowercase().contains("close");
            if may_close {
                for id in self.of_parameters(classes, descriptor).into_iter().flatten() {
                    self.add_for_method(method, Action::Delete(id));
                }
            }
        }
    }

    /// `getActions`. A receiver whose class is missing fits nothing.
    pub fn actions(&self, classes: &Classes, called: &MemberId) -> Vec<Action> {
        let entries = self.entries.borrow();
        let receiver = Type::of_constant(&called.class);
        let entries = entries.get(&called.name).into_iter().flatten().filter(|entry| {
            let fits = match &entry.signature {
                Signature::Any => true,
                Signature::Exact(descriptor) => *descriptor == called.descriptor,
                Signature::Ending(ending) => called.descriptor.ends_with(ending),
            };
            fits && entry.is_static == called.is_static
                && classes.is_subtype_of(&receiver, &entry.receiver).unwrap_or(false)
        });
        entries.flat_map(|entry| entry.actions.iter().copied()).collect()
    }
}
