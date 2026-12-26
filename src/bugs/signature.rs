//! Port of `ba/SignatureConverter` and the name helpers in `PackageMemberAnnotation`.

/// Splits the first type off a descriptor and returns its source form with the rest.
pub fn parse_type(signature: &str) -> (String, &str) {
    let element = signature.trim_start_matches('[');
    let dimensions = signature.len() - element.len();
    let (mut name, rest) = match element.strip_prefix('L').and_then(|s| s.split_once(';')) {
        Some((class, rest)) => (class.replace('/', "."), rest),
        None => (primitive(element).to_owned(), element.get(1..).unwrap_or_default()),
    };
    name.push_str(&"[]".repeat(dimensions));
    (name, rest)
}

/// Source forms of the parameter types of a method descriptor.
pub fn parameter_types(signature: &str) -> Vec<String> {
    let mut rest = signature.strip_prefix('(').unwrap_or(signature);
    let mut types = Vec::new();
    while !rest.is_empty() && !rest.starts_with(')') {
        let (name, tail) = parse_type(rest);
        types.push(name);
        rest = tail;
    }
    types
}

/// `SignatureConverter.convertMethodSignature`
pub fn method_source_form(class_name: &str, name: &str, signature: &str) -> String {
    let types = parameter_types(signature);
    let types: Vec<_> = types.iter().map(|name| shorten("", name)).collect();
    format!("{}.{name}({})", class_name.replace('/', "."), types.join(", "))
}

pub fn return_type(signature: &str) -> String {
    parse_type(signature.rsplit_once(')').map_or(signature, |(_, r)| r)).0
}

fn primitive(signature: &str) -> &'static str {
    match signature.as_bytes().first() {
        Some(b'B') => "byte",
        Some(b'C') => "char",
        Some(b'D') => "double",
        Some(b'F') => "float",
        Some(b'I') => "int",
        Some(b'J') => "long",
        Some(b'S') => "short",
        Some(b'Z') => "boolean",
        _ => "void",
    }
}

/// `className` without its package if that is `package` or `java.lang`.
pub fn shorten<'a>(package: &str, class_name: &'a str) -> &'a str {
    match class_name.rsplit_once('.') {
        Some((own, simple)) if own == package || own == "java.lang" => simple,
        _ => class_name,
    }
}

pub fn package_of(class_name: &str) -> &str {
    class_name.rsplit_once('.').map_or("", |(package, _)| package)
}

pub fn remove_package(class_name: &str) -> &str {
    class_name.rsplit_once('.').map_or(class_name, |(_, simple)| simple)
}

/// Port of `ClassName.extractSimpleName`: also drops enclosing class names. May be empty.
pub fn simple_name(class_name: &str) -> &str {
    after_last(after_last(class_name, '.'), '$')
}

fn after_last(s: &str, separator: char) -> &str {
    match s.rfind(separator) {
        Some(i) if i > 0 => &s[i + 1..],
        _ => s,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_signatures() {
        let signature = "(I[[Ljava/lang/String;ZLa/B;)[J";
        assert_eq!(parameter_types(signature), ["int", "java.lang.String[][]", "boolean", "a.B"]);
        assert_eq!(return_type(signature), "long[]");
    }

    #[test]
    fn extracts_simple_names() {
        assert_eq!(simple_name("a.b.Outer$Inner"), "Inner");
        assert_eq!(simple_name("Outer$"), "");
        assert_eq!(shorten("a.b", "a.b.C"), "C");
        assert_eq!(shorten("a", "a.b.C"), "a.b.C");
    }
}
