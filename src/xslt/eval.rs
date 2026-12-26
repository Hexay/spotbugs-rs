//! Evaluates XPath expressions.

use std::collections::HashMap;
use std::rc::Rc;

use super::functions::call;
use super::tree::{Kind, NodeRef, Tree};
use super::value::{compare, is_true, Item, Sequence};
use super::xpath::{Axis, Expr, NodeTest, Result};

pub type Variables = HashMap<String, Sequence>;

/// Nodes by the name of the key and the value.
pub type Keys = HashMap<String, HashMap<String, Vec<NodeRef>>>;

pub struct Globals {
    pub source: Rc<Tree>,
    pub variables: Variables,
    pub keys: Keys,
}

#[derive(Clone, Copy)]
pub struct Context<'a> {
    pub item: &'a Item,
    pub position: usize,
    pub size: usize,
    pub variables: &'a Variables,
    pub globals: &'a Globals,
}

impl<'a> Context<'a> {
    pub fn eval(&self, expression: &Expr) -> Result<Sequence> {
        let one = |item| Ok(vec![item]);
        match expression {
            Expr::Text(text) => one(Item::Text(text.clone())),
            Expr::Integer(value) => one(Item::Integer(*value)),
            Expr::Decimal(value) => one(Item::Double(*value)),
            Expr::Variable(name) => {
                let value = self.variables.get(name).or_else(|| self.globals.variables.get(name));
                value.cloned().ok_or_else(|| format!("Variable {name} has not been declared"))
            }
            Expr::Context => one(self.item.clone()),
            Expr::Sequence(items) => {
                let mut all = Vec::new();
                for item in items {
                    all.extend(self.eval(item)?);
                }
                Ok(all)
            }
            Expr::If(condition, then, other) => {
                self.eval(if self.test(condition)? { then } else { other })
            }
            Expr::Or(left, right) => one(Item::Bool(self.test(left)? || self.test(right)?)),
            Expr::And(left, right) => one(Item::Bool(self.test(left)? && self.test(right)?)),
            Expr::Compare(operator, left, right) => {
                one(Item::Bool(compare(operator, &self.eval(left)?, &self.eval(right)?)?))
            }
            Expr::Arithmetic(operator, left, right) => {
                calculate(operator, &self.eval(left)?, &self.eval(right)?)
            }
            Expr::Call(name, arguments) => call(self, name, arguments),
            Expr::Root => {
                let node = self.node()?;
                one(Item::Node(NodeRef::new(node.tree, 0)))
            }
            Expr::Path(start, step) => self.path(start, step),
            Expr::Step(axis, test, predicates) => {
                let found = step(&self.node()?, *axis, test);
                self.filter(found.into_iter().map(Item::Node).collect(), predicates)
            }
            Expr::Filter(base, predicates) => self.filter(self.eval(base)?, predicates),
        }
    }

    pub fn test(&self, expression: &Expr) -> Result<bool> {
        is_true(&self.eval(expression)?)
    }

    pub fn node(&self) -> Result<NodeRef> {
        match self.item {
            Item::Node(node) => Ok(node.clone()),
            _ => Err("The context item is not a node".to_owned()),
        }
    }

    /// With another context item.
    pub fn at<'b>(&'b self, item: &'b Item, position: usize, size: usize) -> Context<'b> {
        Context { item, position, size, variables: self.variables, globals: self.globals }
    }

    fn path(&self, start: &Expr, step: &Expr) -> Result<Sequence> {
        let items = self.eval(start)?;
        let mut found = Vec::new();
        for (index, item) in items.iter().enumerate() {
            for result in self.at(item, index + 1, items.len()).eval(step)? {
                match result {
                    Item::Node(node) => found.push(node),
                    _ => return Err("a path to other things than nodes is not ported".to_owned()),
                }
            }
        }
        found.sort_by_key(NodeRef::position);
        found.dedup_by_key(|node| node.position());
        Ok(found.into_iter().map(Item::Node).collect())
    }

    fn filter(&self, mut items: Sequence, predicates: &[Expr]) -> Result<Sequence> {
        for predicate in predicates {
            let size = items.len();
            let mut kept = Vec::new();
            for (index, item) in items.into_iter().enumerate() {
                let value = self.at(&item, index + 1, size).eval(predicate)?;
                let is_kept = match value.as_slice() {
                    [number @ (Item::Integer(_) | Item::Double(_))] => {
                        number.to_number() == (index + 1) as f64
                    }
                    value => is_true(value)?,
                };
                if is_kept {
                    kept.push(item);
                }
            }
            items = kept;
        }
        Ok(items)
    }

    /// Whether a node matches a pattern. The predicates must not depend on the position.
    pub fn matches(&self, node: &NodeRef, pattern: &Expr) -> Result<bool> {
        match pattern {
            Expr::Root => Ok(node.attribute.is_none() && matches!(node.node().kind, Kind::Document)),
            Expr::Path(outer, step) => {
                let parent = node.parent();
                let has_outer = parent.map_or(Ok(false), |parent| self.matches(&parent, outer));
                Ok(has_outer? && self.matches(node, step)?)
            }
            Expr::Step(axis @ (Axis::Child | Axis::Attribute), test, predicates) => {
                let is_attribute = *axis == Axis::Attribute;
                if node.attribute.is_some() != is_attribute || !is_match(node, test) {
                    return Ok(false);
                }
                let item = Item::Node(node.clone());
                for predicate in predicates {
                    if !self.at(&item, 1, 1).test(predicate)? {
                        return Ok(false);
                    }
                }
                Ok(true)
            }
            other => Err(format!("the pattern {other:?} is not ported")),
        }
    }
}

fn calculate(operator: &str, left: &[Item], right: &[Item]) -> Result<Sequence> {
    let (left, right) = match (left, right) {
        ([], _) | (_, []) => return Ok(Vec::new()),
        ([left], [right]) => (left, right),
        _ => return Err("A sequence of more than one item is not allowed".to_owned()),
    };
    if let (Item::Integer(a), Item::Integer(b)) = (left, right) {
        let result = match operator {
            "+" => a.checked_add(*b),
            "-" => a.checked_sub(*b),
            "*" => a.checked_mul(*b),
            "mod" => a.checked_rem(*b),
            _ if *b == 0 => None,
            _ => return Ok(vec![Item::Double(*a as f64 / *b as f64)]),
        };
        return result
            .map(|value| vec![Item::Integer(value)])
            .ok_or_else(|| "Integer division by zero or overflow".to_owned());
    }
    let (a, b) = (left.as_operand()?, right.as_operand()?);
    Ok(vec![Item::Double(match operator {
        "+" => a + b,
        "-" => a - b,
        "*" => a * b,
        "mod" => a % b,
        _ => a / b,
    })])
}

fn step(node: &NodeRef, axis: Axis, test: &NodeTest) -> Vec<NodeRef> {
    let at = |index| NodeRef::new(node.tree.clone(), index);
    let mut found: Vec<NodeRef> = match axis {
        Axis::Parent => node.parent().into_iter().collect(),
        Axis::Child if node.attribute.is_some() => Vec::new(),
        Axis::Child => node.node().children.iter().map(|&index| at(index)).collect(),
        Axis::Attribute => {
            let count = match &node.node().kind {
                Kind::Element { attributes, .. } if node.attribute.is_none() => attributes.len(),
                _ => 0,
            };
            (0..count).map(|index| NodeRef { attribute: Some(index), ..node.clone() }).collect()
        }
        Axis::DescendantOrSelf if node.attribute.is_some() => vec![node.clone()],
        Axis::DescendantOrSelf => {
            let mut indices = Vec::new();
            node.tree.descendants(node.index, &mut indices);
            indices.into_iter().map(at).collect()
        }
    };
    found.retain(|node| is_match(node, test));
    found
}

fn is_match(node: &NodeRef, test: &NodeTest) -> bool {
    match (&node.node().kind, node.attribute, test) {
        (_, _, NodeTest::AnyNode) => true,
        (Kind::Element { attributes, .. }, Some(index), test) => match test {
            NodeTest::Name(name) => attributes[index].0 == *name,
            _ => *test == NodeTest::AnyName,
        },
        // Unprefixed names in the stylesheets have no namespace.
        (Kind::Element { name, namespace, .. }, None, NodeTest::Name(wanted)) => {
            name == wanted && namespace.is_empty()
        }
        (Kind::Element { .. }, None, NodeTest::AnyName) => true,
        (Kind::Text(_), _, NodeTest::AnyText) => true,
        _ => false,
    }
}
