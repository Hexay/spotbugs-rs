//! XPath 1.0, as Jaxen evaluates it on a dom4j document. What is not ported is an error.

use roxmltree::Node;

use crate::xslt::xpath::{parse, Axis, Expr, NodeTest, Result};

/// An attribute if there is an index, else the node.
#[derive(Clone, Copy)]
pub struct Place<'a>(pub Node<'a, 'a>, pub Option<usize>);

enum Value<'a> {
    Places(Vec<Place<'a>>),
    Text(String),
    Number(f64),
    Bool(bool),
}

struct Context<'a> {
    place: Place<'a>,
    position: usize,
    size: usize,
}

pub enum Selection<'a> {
    Places(Vec<Place<'a>>),
    /// Something else, by its class in `java.lang`.
    Value(&'static str),
}

/// `Node.selectNodes` for the document.
pub fn select<'a>(document: Node<'a, 'a>, expression: &str) -> Result<Selection<'a>> {
    let context = Context { place: Place(document, None), position: 1, size: 1 };
    let alternatives = alternatives(expression);
    if let [_, _, ..] = alternatives.as_slice() {
        let mut found = Vec::new();
        for alternative in alternatives {
            found.extend(context.places(&parse(alternative)?)?);
        }
        return Ok(Selection::Places(in_order(found)));
    }
    Ok(match context.eval(&parse(expression)?)? {
        Value::Places(places) => Selection::Places(places),
        Value::Text(_) => Selection::Value("String"),
        Value::Number(_) => Selection::Value("Double"),
        Value::Bool(_) => Selection::Value("Boolean"),
    })
}

/// The parts of a union, which the shared parser does not know. Those inside of predicates stay.
fn alternatives(expression: &str) -> Vec<&str> {
    let mut quote = None;
    let mut depth = 0;
    expression
        .split(|c| {
            match (quote, c) {
                (Some(open), c) if open == c => quote = None,
                (Some(_), _) => {}
                (None, '"' | '\'') => quote = Some(c),
                (None, '[' | '(') => depth += 1,
                (None, ']' | ')') => depth -= 1,
                _ => {}
            }
            c == '|' && quote.is_none() && depth == 0
        })
        .collect()
}

/// Without duplicates.
fn in_order(mut places: Vec<Place>) -> Vec<Place> {
    places.sort_by_key(|Place(node, attribute)| (node.id().get(), *attribute));
    places.dedup_by_key(|Place(node, attribute)| (node.id(), *attribute));
    places
}

impl<'a> Place<'a> {
    fn text(&self) -> String {
        match self.1 {
            Some(index) => self.0.attributes().nth(index).map_or("", |a| a.value()).to_owned(),
            None => self.0.descendants().filter(Node::is_text).filter_map(|n| n.text()).collect(),
        }
    }

    fn along(&self, axis: Axis) -> Vec<Self> {
        let Self(node, attribute) = *self;
        let is_attribute = attribute.is_some();
        match axis {
            Axis::Parent if is_attribute => vec![Self(node, None)],
            Axis::Parent => node.parent().map(|parent| Self(parent, None)).into_iter().collect(),
            Axis::DescendantOrSelf if is_attribute => vec![*self],
            _ if is_attribute => Vec::new(),
            Axis::Child => node.children().map(|child| Self(child, None)).collect(),
            Axis::Attribute => (0..node.attributes().len()).map(|i| Self(node, Some(i))).collect(),
            Axis::DescendantOrSelf => node.descendants().map(|below| Self(below, None)).collect(),
        }
    }

    fn passes(&self, test: &NodeTest) -> bool {
        let Self(node, attribute) = *self;
        let (name, namespace) = match attribute.and_then(|index| node.attributes().nth(index)) {
            Some(attribute) => (attribute.name(), attribute.namespace()),
            None => (node.tag_name().name(), node.tag_name().namespace()),
        };
        let is_named = attribute.is_some() || node.is_element();
        match test {
            NodeTest::AnyNode => true,
            NodeTest::AnyText => attribute.is_none() && node.is_text(),
            NodeTest::AnyName => is_named,
            NodeTest::Name(wanted) => is_named && namespace.is_none() && name == wanted,
        }
    }
}

impl<'a> Context<'a> {
    fn places(&self, expression: &Expr) -> Result<Vec<Place<'a>>> {
        match self.eval(expression)? {
            Value::Places(places) => Ok(places),
            _ => Err("the XPath expression does not select nodes".to_owned()),
        }
    }

    fn eval(&self, expression: &Expr) -> Result<Value<'a>> {
        Ok(match expression {
            Expr::Text(text) => Value::Text(text.clone()),
            Expr::Integer(value) => Value::Number(*value as f64),
            Expr::Decimal(value) => Value::Number(*value),
            Expr::Context => Value::Places(vec![self.place]),
            Expr::Root => Value::Places(vec![Place(self.place.0.document().root(), None)]),
            Expr::Or(a, b) => Value::Bool(self.eval(a)?.is_true() || self.eval(b)?.is_true()),
            Expr::And(a, b) => Value::Bool(self.eval(a)?.is_true() && self.eval(b)?.is_true()),
            Expr::Compare(operator, a, b) => {
                Value::Bool(compare(operator, &self.eval(a)?, &self.eval(b)?))
            }
            Expr::Arithmetic(operator, a, b) => {
                let (a, b) = (self.eval(a)?.number(), self.eval(b)?.number());
                Value::Number(match *operator {
                    "+" => a + b,
                    "-" => a - b,
                    "*" => a * b,
                    "mod" => a % b,
                    _ => a / b,
                })
            }
            Expr::Path(start, step) => {
                let mut found = Vec::new();
                for place in self.places(start)? {
                    found.extend(Context { place, ..*self }.places(step)?);
                }
                Value::Places(in_order(found))
            }
            Expr::Step(axis, test, predicates) => {
                let mut found = self.place.along(*axis);
                found.retain(|place| place.passes(test));
                Value::Places(filter(found, predicates)?)
            }
            Expr::Filter(base, predicates) => {
                Value::Places(filter(self.places(base)?, predicates)?)
            }
            Expr::Call(name, arguments) => self.call(name, arguments)?,
            Expr::Variable(_) | Expr::Sequence(_) | Expr::If(..) => {
                return Err("the XPath expression is not ported".to_owned());
            }
        })
    }

    fn call(&self, name: &str, arguments: &[Expr]) -> Result<Value<'a>> {
        let values = arguments.iter().map(|a| self.eval(a)).collect::<Result<Vec<_>>>()?;
        Ok(match (name, values.as_slice()) {
            ("position", []) => Value::Number(self.position as f64),
            ("last", []) => Value::Number(self.size as f64),
            ("count", [Value::Places(places)]) => Value::Number(places.len() as f64),
            ("not", [value]) => Value::Bool(!value.is_true()),
            ("boolean", [value]) => Value::Bool(value.is_true()),
            ("true", []) => Value::Bool(true),
            ("false", []) => Value::Bool(false),
            ("number", [value]) => Value::Number(value.number()),
            ("string", []) => Value::Text(self.place.text()),
            ("string", [value]) => Value::Text(value.text()),
            ("string-length", []) => Value::Number(self.place.text().chars().count() as f64),
            ("string-length", [value]) => Value::Number(value.text().chars().count() as f64),
            ("contains", [text, part]) => Value::Bool(text.text().contains(&part.text())),
            ("starts-with", [text, start]) => Value::Bool(text.text().starts_with(&start.text())),
            ("concat", [_, _, ..]) => Value::Text(values.iter().map(Value::text).collect()),
            _ => return Err(format!("the XPath function {name} is not ported")),
        })
    }
}

fn filter<'a>(mut places: Vec<Place<'a>>, predicates: &[Expr]) -> Result<Vec<Place<'a>>> {
    for predicate in predicates {
        let size = places.len();
        let mut kept = Vec::new();
        for (index, place) in places.into_iter().enumerate() {
            let position = index + 1;
            let is_kept = match (Context { place, position, size }).eval(predicate)? {
                Value::Number(number) => number == position as f64,
                value => value.is_true(),
            };
            if is_kept {
                kept.push(place);
            }
        }
        places = kept;
    }
    Ok(places)
}

impl Value<'_> {
    fn is_true(&self) -> bool {
        match self {
            Self::Places(places) => !places.is_empty(),
            Self::Text(text) => !text.is_empty(),
            Self::Number(number) => *number != 0.0 && !number.is_nan(),
            Self::Bool(value) => *value,
        }
    }

    fn text(&self) -> String {
        match self {
            Self::Places(places) => places.first().map(Place::text).unwrap_or_default(),
            Self::Text(text) => text.clone(),
            Self::Number(number) => number.to_string(),
            Self::Bool(value) => value.to_string(),
        }
    }

    fn number(&self) -> f64 {
        match self {
            Self::Number(number) => *number,
            Self::Bool(value) => f64::from(u8::from(*value)),
            _ => number_of(&self.text()),
        }
    }
}

fn number_of(text: &str) -> f64 {
    let text = text.trim();
    let is_plain = text.bytes().all(|b| b.is_ascii_digit() || matches!(b, b'-' | b'.'));
    text.parse().ok().filter(|_| is_plain).unwrap_or(f64::NAN)
}

fn compare(operator: &str, a: &Value, b: &Value) -> bool {
    let is_equality = matches!(operator, "=" | "!=");
    let numbers = |a: f64, b: f64| match operator {
        "=" => a == b,
        "!=" => a != b,
        "<" => a < b,
        "<=" => a <= b,
        ">" => a > b,
        _ => a >= b,
    };
    let texts = |a: &str, b: &str| {
        if is_equality { (a == b) == (operator == "=") } else { numbers(number_of(a), number_of(b)) }
    };
    match (a, b) {
        (Value::Bool(_), _) | (_, Value::Bool(_)) => {
            numbers(f64::from(u8::from(a.is_true())), f64::from(u8::from(b.is_true())))
        }
        (Value::Places(a), Value::Places(b)) => {
            let b: Vec<String> = b.iter().map(Place::text).collect();
            a.iter().map(Place::text).any(|a| b.iter().any(|b| texts(&a, b)))
        }
        (Value::Places(a), Value::Number(b)) => a.iter().any(|a| numbers(number_of(&a.text()), *b)),
        (Value::Number(a), Value::Places(b)) => b.iter().any(|b| numbers(*a, number_of(&b.text()))),
        (Value::Places(a), b) => a.iter().any(|a| texts(&a.text(), &b.text())),
        (a, Value::Places(b)) => b.iter().any(|b| texts(&a.text(), &b.text())),
        (Value::Text(a), Value::Text(b)) => texts(a, b),
        (a, b) => numbers(a.number(), b.number()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn count(expression: &str) -> usize {
        let text = "<r><i n='10'>t</i><i n='9'><j/>u</i><k/></r>";
        let document = roxmltree::Document::parse(text).unwrap();
        match select(document.root(), expression).unwrap() {
            Selection::Places(places) => places.len(),
            Selection::Value(class) => panic!("found a {class}"),
        }
    }

    #[test]
    fn selects_nodes() {
        assert_eq!(count("//i[@n]/@n"), 2);
        assert_eq!(count("//i[@n < '10']"), 1);
        assert_eq!(count("/r/*[position() = last()]"), 1);
        assert_eq!(count("//*[text() = 'u' or self]"), 1);
        assert_eq!(count("//node()/.."), 4);
        assert_eq!(count("//k | //i[. = '|'] | //*"), 5);
    }
}
