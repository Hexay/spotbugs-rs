//! Splitting method descriptors.

/// `PreorderVisitor.getNumberArguments`
pub fn argument_count(descriptor: &str) -> usize {
    argument_types(descriptor).count()
}

pub fn argument_types(descriptor: &str) -> impl Iterator<Item = &str> {
    let mut rest = descriptor.strip_prefix('(').unwrap_or(descriptor);
    std::iter::from_fn(move || {
        if rest.is_empty() || rest.starts_with(')') {
            return None;
        }
        let dimensions = rest.len() - rest.trim_start_matches('[').len();
        let end = match rest[dimensions..].starts_with('L') {
            true => rest.find(';')? + 1,
            false => (dimensions + 1).min(rest.len()),
        };
        let (first, tail) = rest.split_at(end);
        rest = tail;
        Some(first)
    })
}

pub fn return_type(descriptor: &str) -> &str {
    descriptor.rsplit_once(')').map_or("", |(_, returned)| returned)
}

/// `ClassName.getPrimitiveType`, for the slashed name of a box.
pub fn unboxed(class: &str) -> Option<&'static str> {
    Some(match class.strip_prefix("java/lang/")? {
        "Integer" => "I",
        "Float" => "F",
        "Double" => "D",
        "Long" => "J",
        "Byte" => "B",
        "Character" => "C",
        "Short" => "S",
        "Boolean" => "Z",
        _ => return None,
    })
}

/// The number of words that a value of this type takes.
pub fn size_of(descriptor: &str) -> usize {
    match descriptor {
        "V" => 0,
        "J" | "D" => 2,
        _ => 1,
    }
}

pub fn arguments_size(descriptor: &str) -> usize {
    argument_types(descriptor).map(size_of).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_descriptors() {
        let descriptor = "(I[[JLa/B;[La/C;Z)[I";
        let types: Vec<_> = argument_types(descriptor).collect();
        assert_eq!(types, ["I", "[[J", "La/B;", "[La/C;", "Z"]);
        assert_eq!(return_type(descriptor), "[I");
        assert_eq!(argument_count("()V"), 0);
        assert_eq!(arguments_size("(I[JJD)V"), 6);
    }
}
