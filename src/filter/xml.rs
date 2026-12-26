//! Ports of the `writeXML` methods of the matchers and of `SignatureConverter`.

use super::matcher::{Compound, Matcher, NameMatch};
use super::Filter;
use crate::report::XmlOutput;

impl Filter {
    /// `writeBodyAsXML`
    pub fn write_xml(&self, xml: &mut XmlOutput) {
        for (matcher, is_disabled) in &self.0 {
            matcher.write_xml(xml, *is_disabled);
        }
    }
}

impl Matcher {
    fn write_xml(&self, xml: &mut XmlOutput, is_disabled: bool) {
        let disabled = ("disabled", is_disabled.then_some("true"));
        let mut element = |tag: &str, attributes: &[(&str, Option<&str>)]| {
            xml.start_tag(tag);
            for (name, value) in attributes {
                if let Some(value) = value {
                    xml.attribute(name, value);
                }
            }
            xml.stop_empty_tag();
        };
        match self {
            Self::Compound(kind, children) => write_compound(xml, *kind, children, is_disabled),
            Self::Bug { codes, patterns, categories } => {
                let lists = [codes, patterns, categories].map(|names| names.join(","));
                let [codes, patterns, categories] =
                    lists.each_ref().map(|list| Some(list.as_str()).filter(|list| !list.is_empty()));
                element(
                    "Bug",
                    &[disabled, ("code", codes), ("pattern", patterns), ("category", categories)],
                );
            }
            Self::Class { name, role } => {
                element("Class", &[("name", name.spec()), disabled, ("role", role.as_deref())]);
            }
            Self::Method { name, signature, role } => {
                // TODO: the original fails for a method without a name, or with only one of
                // `params` and `returns`.
                let parts = signature.spec().and_then(readable_method_signature);
                let (params, returns) = parts.unzip();
                element(
                    "Method",
                    &[
                        ("name", name.spec()),
                        ("params", params.as_deref()),
                        ("returns", returns.as_deref()),
                        ("role", role.as_deref()),
                        disabled,
                    ],
                );
            }
            Self::Field { name, signature, role } => element(
                "Field",
                &[
                    ("name", name.spec()),
                    ("signature", signature.spec()),
                    ("role", role.as_deref()),
                    disabled,
                ],
            ),
            Self::Local(name) => element("Local", &[("name", name.spec()), disabled]),
            Self::Type { descriptor, role, parameters } => element(
                "Type",
                &[
                    ("descriptor", descriptor.spec()),
                    disabled,
                    ("typeParameters", parameters.as_deref()),
                    ("role", role.as_deref()),
                ],
            ),
            Self::Priority(tag, value) => {
                element(tag, &[("value", Some(&value.to_string())), disabled]);
            }
            Self::Rank(value) => element("Rank", &[("value", Some(&value.to_string())), disabled]),
            Self::FirstVersion(version, relation) | Self::LastVersion(version, relation) => {
                let is_first = matches!(self, Self::FirstVersion(..));
                let tag = if is_first { "FirstVersion" } else { "LastVersion" };
                let version = version.to_string();
                let relation = Some(relation.name());
                element(tag, &[("value", Some(&version)), ("relOp", relation), disabled]);
            }
            Self::Annotation(name) => element("Annotation", &[("name", name.spec()), disabled]),
            Self::Source(name) => element("Source", &[("name", name.spec()), disabled]),
        }
    }
}

fn write_compound(xml: &mut XmlOutput, kind: Compound, children: &[Matcher], is_disabled: bool) {
    let tag = match (kind, children) {
        (Compound::And, [only]) => return only.write_xml(xml, is_disabled),
        (Compound::Or, [only]) => return only.write_xml(xml, false),
        (Compound::Not, []) => return,
        (Compound::And, _) => "And",
        (Compound::Or, _) => "Or",
        (Compound::Not, _) => "Not",
    };
    xml.start_tag(tag);
    if is_disabled {
        xml.attribute("disabled", "true");
    }
    xml.stop_tag();
    match kind {
        Compound::Not => children[0].write_xml(xml, is_disabled),
        _ => children.iter().for_each(|child| child.write_xml(xml, false)),
    }
    xml.close_tag(tag);
}

impl NameMatch {
    fn spec(&self) -> Option<&str> {
        match self {
            Self::Any => None,
            Self::Exact(spec) | Self::Pattern(spec, _) => Some(spec),
        }
    }
}

/// The types of the parameters and the result as in source code.
fn readable_method_signature(signature: &str) -> Option<(String, String)> {
    let (mut parameters, returns) = signature.strip_prefix('(')?.split_once(')')?;
    let mut names = Vec::new();
    while !parameters.is_empty() {
        let (name, rest) = next_type(parameters)?;
        names.push(name);
        parameters = rest;
    }
    Some((names.join(", "), next_type(returns)?.0))
}

/// `parseNext`
fn next_type(signature: &str) -> Option<(String, &str)> {
    if let Some(element) = signature.strip_prefix('[') {
        let (name, rest) = next_type(element)?;
        return Some((name + "[]", rest));
    }
    if let Some(class) = signature.strip_prefix('L') {
        let (name, rest) = class.split_once(';')?;
        return Some((name.replace('/', "."), rest));
    }
    let name = match signature.chars().next()? {
        'B' => "byte",
        'C' => "char",
        'D' => "double",
        'F' => "float",
        'I' => "int",
        'J' => "long",
        'S' => "short",
        'Z' => "boolean",
        'V' => "void",
        _ => return None,
    };
    Some((name.to_owned(), &signature[1..]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_method_signatures() {
        let (params, returns) = readable_method_signature("(I[[La/B;)V").unwrap();
        assert_eq!((params.as_str(), returns.as_str()), ("int, a.B[][]", "void"));
    }

    #[test]
    fn writes_what_it_read() {
        let xml = "<Filter><Match disabled='true'><Class name='~a.*'/></Match>
            <Match><Bug code='A, B'/><Confidence value='1'/></Match></Filter>";
        let document = roxmltree::Document::parse(xml).unwrap();
        let mut output = XmlOutput::begin_document();
        Filter::from_element(document.root_element()).ok().unwrap().write_xml(&mut output);
        let text = output.finish();
        assert!(text.contains("<Class name=\"~a.*\" disabled=\"true\"/>\n<And>"), "{text}");
        assert!(text.contains("<Bug code=\"A,B\"/>\n  <Confidence value=\"1\"/>\n</And>"), "{text}");
    }
}
