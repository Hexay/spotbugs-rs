//! Port of `BuildStringPassthruGraph` and its `StringPassthruDatabase`: which methods hand a string
//! parameter unchanged to which others.

use std::collections::{HashMap, VecDeque};

use super::context::{ClassContext, ACC_STATIC};
use super::method_context::MethodContext;
use crate::analysis::MemberId;
use crate::bugs::BugReporter;
use crate::classfile::descriptor::{argument_count, argument_types, arguments_size, size_of};
use crate::classfile::instructions::op;
use crate::classfile::reader::Result;
use crate::classfile::MemberRef;
use crate::java::{string_hash, JavaHash, JavaHashMap};

/// A method and the index of one of its parameters.
#[derive(Clone, PartialEq, Eq, Hash)]
struct Parameter {
    method: MemberId,
    index: usize,
}

type Parameters = JavaHashMap<Parameter, ()>;

/// Methods with the indexes of those parameters that end up in a certain kind of method.
pub type LinkedMethods = HashMap<MemberId, Vec<usize>>;

#[derive(Default)]
pub struct StringPassthru {
    /// From the parameters of called methods to those of their callers.
    graph: HashMap<Parameter, Parameters>,
}

impl JavaHash for Parameter {
    fn java_hash(&self) -> i32 {
        let combine = |hashes: [i32; 3], count: usize| {
            hashes[..count].iter().fold(1i32, |all, hash| all.wrapping_mul(31).wrapping_add(*hash))
        };
        let MemberId { class, name, descriptor, is_static, .. } = &self.method;
        let name_and_type = combine([string_hash(name), string_hash(descriptor), 0], 2);
        let flag = if *is_static { 1231 } else { 1237 };
        let method = combine([string_hash(class), name_and_type, flag], 3);
        combine([method, self.index as i32, 0], 2)
    }
}

const CONSTRUCTORS_WITH_FILE_NAME: [(&str, &str); 20] = [
    ("java/io/File", "(Ljava/lang/String;)V"),
    ("java/io/File", "(Ljava/lang/String;Ljava/lang/String;)V"),
    ("java/io/RandomAccessFile", "(Ljava/lang/String;Ljava/lang/String;)V"),
    ("java/io/FileReader", "(Ljava/lang/String;)V"),
    ("java/io/FileWriter", "(Ljava/lang/String;)V"),
    ("java/io/FileWriter", "(Ljava/lang/String;Z)V"),
    ("java/io/FileInputStream", "(Ljava/lang/String;)V"),
    ("java/io/FileOutputStream", "(Ljava/lang/String;)V"),
    ("java/io/FileOutputStream", "(Ljava/lang/String;Z)V"),
    ("java/util/Formatter", "(Ljava/lang/String;)V"),
    ("java/util/Formatter", "(Ljava/lang/String;Ljava/lang/String;)V"),
    ("java/util/Formatter", "(Ljava/lang/String;Ljava/lang/String;Ljava/util/Locale;)V"),
    ("java/util/jar/JarFile", "(Ljava/lang/String;)V"),
    ("java/util/jar/JarFile", "(Ljava/lang/String;Z)V"),
    ("java/util/zip/ZipFile", "(Ljava/lang/String;)V"),
    ("java/util/zip/ZipFile", "(Ljava/lang/String;Ljava/nio/charset/Charset;)V"),
    ("java/io/PrintStream", "(Ljava/lang/String;)V"),
    ("java/io/PrintStream", "(Ljava/lang/String;Ljava/lang/String;)V"),
    ("java/io/PrintWriter", "(Ljava/lang/String;)V"),
    ("java/io/PrintWriter", "(Ljava/lang/String;Ljava/lang/String;)V"),
];

const PATH_FACTORIES: [(&str, &str); 2] =
    [("java/nio/file/Path", "of"), ("java/nio/file/Paths", "get")];
const PATH_DESCRIPTOR: &str = "(Ljava/lang/String;[Ljava/lang/String;)Ljava/nio/file/Path;";

/// Constructors of `File` with the file name as second parameter.
const CHILD_CONSTRUCTORS: [&str; 2] =
    ["(Ljava/lang/String;Ljava/lang/String;)V", "(Ljava/io/File;Ljava/lang/String;)V"];

pub fn visit(
    passthru: &mut StringPassthru,
    class: &ClassContext,
    _: &mut BugReporter,
) -> Result<()> {
    for method in class.methods_with_code() {
        passthru.visit_method(&method)?;
    }
    Ok(())
}

impl StringPassthru {
    fn visit_method(&mut self, method: &MethodContext) -> Result<()> {
        let descriptor = &method.method.descriptor;
        let is_static = method.method.access & ACC_STATIC != 0;
        // By register: the string parameter that it still holds.
        let mut slot = usize::from(!is_static);
        let mut parameters = vec![None; slot + arguments_size(descriptor)];
        for (index, argument) in argument_types(descriptor).enumerate() {
            if argument == "Ljava/lang/String;" {
                parameters[slot] = Some(index);
            }
            slot += size_of(argument);
        }
        if parameters.iter().all(Option::is_none) {
            return Ok(());
        }
        let mut passed: Vec<Vec<Parameter>> = vec![Vec::new(); argument_count(descriptor)];
        let mut scan = method.stack_scan();
        while let Some(at) = scan.next()? {
            if at.instruction.is_store() {
                let register = at.instruction.register().map(usize::from);
                let stored = register.and_then(|register| parameters.get_mut(register)?.take());
                if let Some(index) = stored {
                    passed[index].clear();
                }
            }
            if !matches!(at.opcode(), op::INVOKEVIRTUAL..=op::INVOKEINTERFACE) {
                continue;
            }
            let called = method.class.class.constants.member(at.instruction.index())?;
            let count = argument_count(called.descriptor);
            for index in 0..count {
                let register = scan.stack.item(count - 1 - index).borrow().register;
                let known = usize::try_from(register).ok().and_then(|r| *parameters.get(r)?);
                if let Some(parameter) = known {
                    let method = MemberId::unresolved(called, at.opcode() == op::INVOKESTATIC);
                    passed[parameter].push(Parameter { method, index });
                }
            }
        }
        let caller = MemberRef { class: &method.class.class.name, name: &method.method.name, descriptor };
        for (index, called) in passed.into_iter().enumerate() {
            for called in called {
                let method = MemberId::unresolved(caller, is_static);
                self.graph.entry(called).or_default().insert(Parameter { method, index }, ());
            }
        }
        Ok(())
    }

    /// `findLinkedMethods`: these methods and all that pass a parameter on to them.
    pub fn linked_methods(
        &self,
        methods: impl IntoIterator<Item = (MemberId, usize)>,
    ) -> LinkedMethods {
        let mut wanted = Parameters::new();
        for (method, index) in methods {
            wanted.insert(Parameter { method, index }, ());
        }
        let mut found = Parameters::for_set_copy(wanted.len());
        let mut unchecked = VecDeque::new();
        for parameter in wanted.keys() {
            found.insert(parameter.clone(), ());
            unchecked.push_back(parameter.clone());
        }
        while let Some(parameter) = unchecked.pop_front() {
            let Some(callers) = self.graph.get(&parameter) else { continue };
            for caller in callers.keys() {
                if !found.contains_key(caller) {
                    found.insert(caller.clone(), ());
                    unchecked.push_back(caller.clone());
                }
            }
        }
        let mut linked = LinkedMethods::new();
        for Parameter { method, index } in found.keys() {
            linked.entry(method.clone()).or_default().push(*index);
        }
        linked
    }

    /// `getFileNameStringMethods`
    pub fn file_name_methods(&self) -> LinkedMethods {
        let method = |class, name, descriptor, is_static| {
            MemberId::unresolved(MemberRef { class, name, descriptor }, is_static)
        };
        let constructors = CONSTRUCTORS_WITH_FILE_NAME;
        let constructors = constructors.map(|(class, d)| (method(class, "<init>", d, false), 0));
        let factories =
            PATH_FACTORIES.map(|(class, name)| (method(class, name, PATH_DESCRIPTOR, true), 0));
        let children = CHILD_CONSTRUCTORS.map(|d| (method("java/io/File", "<init>", d, false), 1));
        self.linked_methods(constructors.into_iter().chain(factories).chain(children))
    }
}
