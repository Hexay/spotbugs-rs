//! Port of `SignatureUtil`.

/// A signature, or a regular expression with a `~` if only one part is known.
pub fn method_signature(params: Option<String>, returns: Option<String>) -> Option<String> {
    let parameters = params.map(|params| {
        let types = params.split([' ', '\t', '\n', '\r', '\x0C', ',']).filter(|t| !t.is_empty());
        types.map(|name| signature_of(name, returns.is_none())).collect::<String>()
    });
    Some(match (parameters, returns) {
        (None, None) => return None,
        (Some(params), Some(returns)) => format!("({params}){}", signature_of(&returns, false)),
        (Some(params), None) => format!("~\\({params}\\).*"),
        (None, Some(returns)) => format!("~\\(.*\\){}", signature_of(&returns, true)),
    })
}

pub fn field_signature(name: &str) -> String {
    signature_of(name, false)
}

fn signature_of(name: &str, regex: bool) -> String {
    if let Some(element) = name.strip_suffix("[]") {
        let escape = if regex { "\\" } else { "" };
        return format!("{escape}[{}", signature_of(element, regex));
    }
    match name {
        "boolean" => "Z".to_owned(),
        "byte" => "B".to_owned(),
        "char" => "C".to_owned(),
        "short" => "S".to_owned(),
        "int" => "I".to_owned(),
        "long" => "J".to_owned(),
        "float" => "F".to_owned(),
        "double" => "D".to_owned(),
        "void" => "V".to_owned(),
        // Class names are not escaped in a regular expression, so `$` only matches at the end.
        _ => format!("L{};", name.replace('.', "/")),
    }
}

#[cfg(test)]
mod tests {
    use super::method_signature;

    #[test]
    fn builds_signatures_and_expressions() {
        let build = |params: Option<&str>, returns: Option<&str>| {
            method_signature(params.map(str::to_owned), returns.map(str::to_owned)).unwrap()
        };
        assert_eq!(build(Some("int, a.B[]"), Some("void")), "(I[La/B;)V");
        assert_eq!(build(Some("int[]"), None), "~\\(\\[I\\).*");
        assert_eq!(build(None, Some("a.B")), "~\\(.*\\)La/B;");
    }
}
