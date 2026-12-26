//! Reads a stylesheet: the part of XSLT 2.0 that those of SpotBugs use.

use roxmltree::{Document, Node};

use super::output::OutputProperties;
use super::xpath::{parse as parse_xpath, Axis, Expr, NodeTest, Result};

const XSL: &str = "http://www.w3.org/1999/XSL/Transform";

/// The value of an attribute, with expressions in braces.
pub type ValueTemplate = Vec<TemplatePart>;

pub enum TemplatePart {
    Text(String),
    Expression(Expr),
}

/// A variable, a parameter or the argument for one.
pub struct Binding {
    pub name: String,
    pub value: BoundValue,
}

pub enum BoundValue {
    Expression(Expr),
    /// Content becomes a document; without any, it is an empty text.
    Content(Vec<Instruction>),
}

pub struct SortKey {
    pub select: Expr,
    pub is_numeric: bool,
    pub is_descending: bool,
}

pub enum Instruction {
    /// Text, and whether it is written without escaping.
    Text(String, bool),
    ValueOf(Expr, bool),
    CopyOf(Expr),
    Element { name: String, namespace: String, attributes: Vec<(String, ValueTemplate)>, content: Vec<Instruction> },
    Attribute(ValueTemplate, Vec<Instruction>),
    Variable(Binding),
    Parameter(Binding),
    /// Branches with their conditions.
    Choose(Vec<(Option<Expr>, Vec<Instruction>)>),
    ForEach(Expr, Vec<SortKey>, Vec<Instruction>),
    ApplyTemplates(Expr, Vec<SortKey>, Vec<Binding>),
    CallTemplate(String, Vec<Binding>),
}

pub struct Template {
    pub name: Option<String>,
    pub pattern: Option<Expr>,
    pub priority: f64,
    pub content: Vec<Instruction>,
}

pub struct Key {
    pub name: String,
    pub pattern: Expr,
    pub value: Expr,
}

#[derive(Default)]
pub struct Stylesheet {
    pub output: OutputProperties,
    pub variables: Vec<Binding>,
    pub keys: Vec<Key>,
    pub templates: Vec<Template>,
}

impl Stylesheet {
    pub fn parse(xml: &str) -> Result<Self> {
        let document = Document::parse(xml).map_err(|e| e.to_string())?;
        let mut found = Self::default();
        for node in document.root_element().children().filter(Node::is_element) {
            match instruction_name(node) {
                Some("output") => found.output = read_output(node),
                Some("variable" | "param") => found.variables.push(binding(node)?),
                Some("key") => found.keys.push(Key {
                    name: required(node, "name")?.to_owned(),
                    pattern: parse_xpath(required(node, "match")?)?,
                    value: parse_xpath(required(node, "use")?)?,
                }),
                Some("template") => found.templates.push(template(node)?),
                _ => return Err(unknown(node)),
            }
        }
        Ok(found)
    }
}

/// The local name of an element of XSLT itself.
fn instruction_name<'a>(node: Node<'a, '_>) -> Option<&'a str> {
    (node.tag_name().namespace() == Some(XSL)).then(|| node.tag_name().name())
}

fn unknown(node: Node) -> String {
    format!("{} is not ported in this place of a stylesheet", node.tag_name().name())
}

fn required<'a>(node: Node<'a, '_>, name: &str) -> Result<&'a str> {
    let missing = || format!("xsl:{} without the attribute {name}", node.tag_name().name());
    node.attribute(name).ok_or_else(missing)
}

fn read_output(node: Node) -> OutputProperties {
    let is_yes = |name| node.attribute(name) == Some("yes");
    OutputProperties {
        omits_declaration: is_yes("omit-xml-declaration"),
        indents: is_yes("indent"),
        public_id: node.attribute("doctype-public").map(str::to_owned),
        system_id: node.attribute("doctype-system").map(str::to_owned),
    }
}

fn template(node: Node) -> Result<Template> {
    if node.attribute("mode").is_some() {
        return Err("modes of templates are not ported".to_owned());
    }
    let pattern = node.attribute("match").map(parse_xpath).transpose()?;
    let priority = match node.attribute("priority") {
        Some(priority) => priority.parse().map_err(|_| format!("invalid priority {priority}"))?,
        None => default_priority(pattern.as_ref()),
    };
    let name = node.attribute("name").map(str::to_owned);
    Ok(Template { name, pattern, priority, content: content(node)? })
}

fn default_priority(pattern: Option<&Expr>) -> f64 {
    match pattern {
        Some(Expr::Root) => -0.5,
        Some(Expr::Step(Axis::Child | Axis::Attribute, test, predicates)) => match test {
            _ if !predicates.is_empty() => 0.5,
            NodeTest::Name(_) => 0.0,
            _ => -0.5,
        },
        _ => 0.5,
    }
}

fn binding(node: Node) -> Result<Binding> {
    let value = match node.attribute("select") {
        Some(select) => BoundValue::Expression(parse_xpath(select)?),
        None => BoundValue::Content(content(node)?),
    };
    Ok(Binding { name: required(node, "name")?.to_owned(), value })
}

fn bindings(node: Node) -> Result<Vec<Binding>> {
    children(node, "with-param").map(binding).collect()
}

fn children<'a, 'i>(node: Node<'a, 'i>, name: &'static str) -> impl Iterator<Item = Node<'a, 'i>> {
    node.children().filter(move |child| instruction_name(*child) == Some(name))
}

fn sort_keys(node: Node) -> Result<Vec<SortKey>> {
    let read = |node: Node| {
        Ok(SortKey {
            select: parse_xpath(node.attribute("select").unwrap_or("."))?,
            is_numeric: node.attribute("data-type") == Some("number"),
            is_descending: node.attribute("order") == Some("descending"),
        })
    };
    children(node, "sort").map(read).collect()
}

fn content(node: Node) -> Result<Vec<Instruction>> {
    let mut found = Vec::new();
    for child in node.children() {
        if child.is_element() {
            found.extend(instruction(child)?);
        } else if let Some(text) = child.text().filter(|_| child.is_text()) {
            if !text.trim_matches([' ', '\t', '\n', '\r']).is_empty() {
                found.push(Instruction::Text(text.to_owned(), false));
            }
        }
    }
    Ok(found)
}

/// `None` for elements that belong to the one around them.
fn instruction(node: Node) -> Result<Option<Instruction>> {
    let is_raw = node.attribute("disable-output-escaping") == Some("yes");
    let select = || parse_xpath(required(node, "select")?);
    let Some(name) = instruction_name(node) else { return literal_element(node).map(Some) };
    Ok(Some(match name {
        "text" => {
            let text = node.children().filter_map(|child| child.text()).collect();
            Instruction::Text(text, is_raw)
        }
        "value-of" => Instruction::ValueOf(select()?, is_raw),
        "copy-of" => Instruction::CopyOf(select()?),
        "attribute" => {
            Instruction::Attribute(value_template(required(node, "name")?)?, content(node)?)
        }
        "variable" => Instruction::Variable(binding(node)?),
        "param" => Instruction::Parameter(binding(node)?),
        "if" => Instruction::Choose(vec![branch(node)?]),
        "choose" => {
            let branches = node.children().filter(Node::is_element).map(branch);
            Instruction::Choose(branches.collect::<Result<_>>()?)
        }
        "for-each" => Instruction::ForEach(select()?, sort_keys(node)?, content(node)?),
        "apply-templates" => {
            let select = parse_xpath(node.attribute("select").unwrap_or("node()"))?;
            Instruction::ApplyTemplates(select, sort_keys(node)?, bindings(node)?)
        }
        "call-template" => {
            Instruction::CallTemplate(required(node, "name")?.to_owned(), bindings(node)?)
        }
        "sort" => return Ok(None),
        _ => return Err(unknown(node)),
    }))
}

/// `xsl:if`, `xsl:when` or `xsl:otherwise`
fn branch(node: Node) -> Result<(Option<Expr>, Vec<Instruction>)> {
    let test = match instruction_name(node) {
        Some("otherwise") => None,
        _ => Some(parse_xpath(required(node, "test")?)?),
    };
    Ok((test, content(node)?))
}

fn literal_element(node: Node) -> Result<Instruction> {
    let attributes = node.attributes().map(|attribute| {
        Ok((attribute.name().to_owned(), value_template(attribute.value())?))
    });
    Ok(Instruction::Element {
        name: node.tag_name().name().to_owned(),
        namespace: node.tag_name().namespace().unwrap_or_default().to_owned(),
        attributes: attributes.collect::<Result<_>>()?,
        content: content(node)?,
    })
}

/// Doubled braces, which stand for themselves, are not ported.
fn value_template(text: &str) -> Result<ValueTemplate> {
    let mut parts = Vec::new();
    let mut rest = text;
    while let Some((before, tail)) = rest.split_once('{') {
        let (expression, tail) =
            tail.split_once('}').ok_or_else(|| format!("unmatched brace in {text}"))?;
        parts.push(TemplatePart::Text(before.to_owned()));
        parts.push(TemplatePart::Expression(parse_xpath(expression)?));
        rest = tail;
    }
    parts.push(TemplatePart::Text(rest.to_owned()));
    Ok(parts)
}
