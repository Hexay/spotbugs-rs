//! What the original assumes about methods, mostly of the JDK.

use super::MethodId;
use crate::analysis::{Classes, MemberId};
use crate::stack::Item;

const NUMBERS: &[&str] = &[
    "java/lang/Integer", "java/lang/Long", "java/lang/Double", "java/lang/Float", "java/lang/Byte",
    "java/lang/Short", "java/math/BigInteger", "java/math/BigDecimal",
];

const COLLECTION_GETTERS: &[&str] = &[
    "contains", "containsKey", "containsValue", "get", "indexOf", "lastIndexOf", "iterator",
    "listIterator", "isEmpty", "size", "getOrDefault", "subList", "keys", "elements", "keySet",
    "entrySet", "values", "stream", "firstKey", "lastKey", "headMap", "tailMap", "subMap", "peek",
    "mappingCount",
];

const OBJECT_ONLY_CLASSES: &[&str] = &[
    "java/lang/StringBuffer", "java/lang/StringBuilder", "java/util/regex/Matcher",
    "java/io/ByteArrayOutputStream", "java/util/concurrent/atomic/AtomicBoolean",
    "java/util/concurrent/atomic/AtomicInteger", "java/util/concurrent/atomic/AtomicLong",
    "java/awt/Point",
];

/// Class, name, descriptor and whether the original takes it for a static method.
type Method = (&'static str, &'static str, &'static str, bool);

const OBJECT_ONLY_METHODS: &[Method] = &[
    // What the original turns stores into arrays and fields into.
    ("java/lang/Array", "set", "(ILjava/lang/Object;)V", false),
    ("java/lang/Object", "putField", "(Ljava/lang/Object;)V", false),
    ("java/util/Iterator", "next", "()Ljava/lang/Object;", false),
    ("java/util/Enumeration", "nextElement", "()Ljava/lang/Object;", false),
    ("java/lang/Throwable", "fillInStackTrace", "()Ljava/lang/Throwable;", false),
];

const PURE_METHODS: &[Method] = &[
    ("java/lang/Object", "getClass", "()Ljava/lang/Class;", false),
    ("java/lang/Class", "getName", "()Ljava/lang/String;", false),
    ("java/lang/Object", "hashCode", "()I", false),
    ("java/lang/reflect/Array", "newInstance", "(Ljava/lang/Class;I)Ljava/lang/Object;", false),
    ("java/lang/Class", "getResource", "(Ljava/lang/String;)Ljava/net/URL;", false),
    ("java/lang/Class", "getSimpleName", "()Ljava/lang/String;", false),
    ("java/lang/Class", "getMethods", "()[Ljava/lang/reflect/Method;", false),
    ("java/lang/Class", "getSuperclass", "()Ljava/lang/Class;", false),
    ("java/lang/Runtime", "availableProcessors", "()I", false),
    ("java/lang/Runtime", "maxMemory", "()J", false),
    ("java/lang/Runtime", "totalMemory", "()J", false),
    ("java/lang/Iterable", "iterator", "()Ljava/util/Iterator;", false),
    ("java/lang/Comparable", "compareTo", "(Ljava/lang/Object;)I", false),
    ("java/util/Arrays", "deepEquals", "([Ljava/lang/Object;[Ljava/lang/Object;)Z", true),
    ("java/util/Enumeration", "hasMoreElements", "()Z", false),
    ("java/util/Iterator", "hasNext", "()Z", false),
    ("java/util/Comparator", "compare", "(Ljava/lang/Object;Ljava/lang/Object;)I", false),
    (
        "java/util/logging/LogManager",
        "getLogger",
        "(Ljava/lang/String;)Ljava/util/logging/Logger;",
        true,
    ),
    (
        "org/apache/log4j/LogManager",
        "getLogger",
        "(Ljava/lang/String;)Lorg/apache/log4j/Logger;",
        true,
    ),
];

const NEW_OBJECT_METHODS: &[Method] = &[
    ("java/util/Vector", "elements", "()Ljava/util/Enumeration;", false),
    ("java/util/Hashtable", "elements", "()Ljava/util/Enumeration;", false),
    ("java/util/Hashtable", "keys", "()Ljava/util/Enumeration;", false),
    ("java/lang/reflect/Array", "newInstance", "(Ljava/lang/Class;I)Ljava/lang/Object;", false),
];

fn is_in(table: &[Method], method: &MemberId) -> bool {
    let MemberId { class, name, descriptor, is_static, .. } = method;
    table.contains(&(class.as_str(), name.as_str(), descriptor.as_str(), *is_static))
}

/// `hasNoSideEffect`
pub fn is_pure(method: &MemberId) -> bool {
    let MemberId { class, name, descriptor, is_static, .. } = method;
    let (class, name, descriptor) = (class.as_str(), name.as_str(), descriptor.as_str());
    match class {
        "java/lang/String" => {
            return name != "getChars" && !(name == "getBytes" && descriptor == "(II[BI)V");
        }
        "java/lang/Math" => return name != "random",
        "java/lang/Throwable" => return name.starts_with("get"),
        "java/lang/Character" => return name != "toChars",
        "java/lang/Class" if name.starts_with("is") || name == "desiredAssertionStatus" => {
            return true;
        }
        "java/awt/Color" if name == "<init>" => return true,
        // The original asks the wrong way round, which a class named `Pattern` also meets.
        _ if "java/util/regex/Pattern".contains(class) => {
            return name != "compile" && name != "<init>";
        }
        _ => {}
    }
    let is_dom_getter = class.starts_with("org/w3c/dom/")
        && (name.starts_with("get") || name.starts_with("has") || name == "item");
    if is_dom_getter || class.starts_with('[') && name == "clone" {
        return true;
    }
    if is_collection(class) || class.ends_with("Hashtable") || class.ends_with("Dictionary") {
        if class == "java/util/LinkedHashMap" && name.starts_with("get") {
            return false;
        }
        if COLLECTION_GETTERS.contains(&name)
            || name == "toArray" && descriptor == "()[Ljava/lang/Object;"
        {
            return true;
        }
    }
    if class == "java/util/Arrays" && matches!(name, "copyOf" | "copyOfRange" | "binarySearch")
        || class == "java/util/Collections" && name == "binarySearch"
        || name.starts_with("$SWITCH_TABLE$")
        || name == "<init>" && is_object_only_class(class)
        || name == "toString"
            && descriptor == "()Ljava/lang/String;"
            && class.starts_with("java/")
    {
        return true;
    }
    if NUMBERS.contains(&class) {
        return !descriptor.starts_with("(Ljava/lang/String;");
    }
    !is_static && name == "equals" && descriptor == "(Ljava/lang/Object;)Z"
        || is_in(PURE_METHODS, method)
}

/// `hasNoSideEffectUnknown`: for methods that were not visited.
pub fn is_probably_pure(method: &MemberId, classes: &Classes) -> bool {
    let MemberId { class, name, descriptor, is_static, .. } = method;
    match name.as_str() {
        "<clinit>" => *is_static,
        "values" => {
            *is_static
                && descriptor.starts_with("()")
                && classes.is_subtype(class, "java/lang/Enum")
        }
        "toString" => !is_static && descriptor == "()Ljava/lang/String;",
        "hashCode" => !is_static && descriptor == "()I",
        _ => false,
    }
}

/// `isObjectOnlyMethod`
pub fn is_object_only(method: &MemberId) -> bool {
    let MemberId { class, name, is_static, .. } = method;
    if *is_static || matches!(name.as_str(), "<init>" | "forEach") {
        return false;
    }
    let is_in_package = |prefixes: &[&str]| prefixes.iter().any(|prefix| class.starts_with(prefix));
    let starts_with = |prefixes: &[&str]| prefixes.iter().any(|prefix| name.starts_with(prefix));
    is_object_only_class(class)
        || is_in_package(&["javax/xml/"]) && starts_with(&["next"])
        || is_in_package(&["java/net/", "javax/servlet", "jakarta/servlet"])
            && starts_with(&["remove", "add", "set"])
        || is_in(OBJECT_ONLY_METHODS, method)
}

fn is_object_only_class(class: &str) -> bool {
    OBJECT_ONLY_CLASSES.contains(&class)
        || class.starts_with("java/lang/")
            && (class.ends_with("Error") || class.ends_with("Exception"))
        || is_collection(class)
}

fn is_collection(class: &str) -> bool {
    const KINDS: &[&str] = &["Set", "Map", "Collection", "List", "Queue", "Deque", "Vector"];
    class.starts_with("java/util/") && KINDS.iter().any(|kind| class.ends_with(kind))
}

/// `changedArg`: the argument that a method changes, if that is all it does.
pub fn changed_argument(method: &MethodId, classes: &Classes) -> Option<usize> {
    const ARRAY_COPY: Method =
        ("java/lang/System", "arraycopy", "(Ljava/lang/Object;ILjava/lang/Object;II)V", true);
    if is_in(&[ARRAY_COPY], method) {
        return Some(2);
    }
    let class = method.class.as_str();
    let changes_first = match method.name.as_str() {
        "toArray" => {
            method.descriptor == "([Ljava/lang/Object;)[Ljava/lang/Object;"
                && classes.is_subtype(class, "java/util/Collection")
        }
        "sort" | "fill" | "reverse" | "shuffle" => {
            matches!(class, "java/util/Arrays" | "java/util/Collections")
        }
        _ => false,
    };
    changes_first.then_some(0)
}

/// `isNew`
pub fn is_new(item: &Item, classes: &Classes) -> bool {
    item.is_newly_allocated()
        || item.returned_by().is_some_and(|method| {
            method.name == "iterator"
                && method.descriptor == "()Ljava/util/Iterator;"
                && classes.is_subtype(&method.class, "java/lang/Iterable")
                || method.name == "clone" && method.class.starts_with('[')
                || is_in(NEW_OBJECT_METHODS, method)
        })
}
