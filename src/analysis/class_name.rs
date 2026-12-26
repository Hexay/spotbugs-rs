//! Port of the checks in `util/ClassName.java`.

/// `isLocalOrAnonymous`
pub fn is_local_or_anonymous(name: &str) -> bool {
    name.rsplit_once('$').is_some_and(|(_, last)| last.starts_with(char::is_numeric))
}

pub fn is_valid(name: &str) -> bool {
    !name.is_empty()
        && (is_binary_name(name)
            || !name.contains(['/', '[', ';'])
            || is_array_descriptor(name)
            || is_class_descriptor(name))
}

fn is_binary_name(name: &str) -> bool {
    !name.contains(['.', '[', ';'])
}

fn is_array_descriptor(name: &str) -> bool {
    name.strip_prefix('[').is_some_and(|tail| {
        is_array_descriptor(tail)
            || is_class_descriptor(tail)
            || matches!(tail, "B" | "C" | "D" | "F" | "I" | "J" | "S" | "Z")
    })
}

fn is_class_descriptor(name: &str) -> bool {
    name.strip_prefix('L').and_then(|n| n.strip_suffix(';')).is_some_and(is_binary_name)
}
