//! Executes a stylesheet.

use std::cmp::Ordering;
use std::collections::HashMap;
use std::rc::Rc;

use super::eval::{Context, Globals, Keys, Variables};
use super::output::Output;
use super::stylesheet::{
    Binding, BoundValue, Instruction, SortKey, Stylesheet, TemplatePart, ValueTemplate,
};
use super::tree::{Kind, NodeRef, Tree};
use super::value::{joined_text, single_text, Item, Sequence};
use super::writer::{build_tree, Writer};
use super::xpath::Result;
use crate::java::compare_strings;

/// The start of the message for a sort key with several items.
pub const SORT_ERROR: &str =
    "A sequence of more than one item is not allowed as the @select attribute of xsl:sort";

pub struct Transformer<'a> {
    stylesheet: &'a Stylesheet,
    globals: Globals,
}

impl<'a> Transformer<'a> {
    pub fn new(stylesheet: &'a Stylesheet, source: Tree) -> Result<Self> {
        let source = Rc::new(source);
        let globals = Globals { source, variables: Variables::new(), keys: Keys::new() };
        let mut transformer = Self { stylesheet, globals };
        transformer.read_keys()?;
        for binding in &stylesheet.variables {
            let root = transformer.root();
            let value = transformer.bound_value(&transformer.context(&root, &Variables::new()), &binding.value)?;
            transformer.globals.variables.insert(binding.name.clone(), value);
        }
        Ok(transformer)
    }

    pub fn run(&self, output: &mut dyn Output) -> Result<()> {
        let root = NodeRef::new(self.globals.source.clone(), 0);
        self.apply(&root, 1, 1, Variables::new(), &mut Writer::new(output))
    }

    fn root(&self) -> Item {
        Item::Node(NodeRef::new(self.globals.source.clone(), 0))
    }

    fn context<'b>(&'b self, item: &'b Item, variables: &'b Variables) -> Context<'b> {
        Context { item, position: 1, size: 1, variables, globals: &self.globals }
    }

    fn read_keys(&mut self) -> Result<()> {
        let mut keys = Keys::new();
        let none = Variables::new();
        for key in &self.stylesheet.keys {
            let mut nodes: HashMap<String, Vec<NodeRef>> = HashMap::new();
            for index in 0..self.globals.source.0.len() {
                let node = NodeRef::new(self.globals.source.clone(), index);
                let item = Item::Node(node.clone());
                let context = self.context(&item, &none);
                if context.matches(&node, &key.pattern)? {
                    for value in context.eval(&key.value)? {
                        nodes.entry(value.to_text()).or_default().push(node.clone());
                    }
                }
            }
            keys.insert(key.name.clone(), nodes);
        }
        self.globals.keys = keys;
        Ok(())
    }

    fn bound_value(&self, context: &Context, value: &BoundValue) -> Result<Sequence> {
        match value {
            BoundValue::Expression(expression) => context.eval(expression),
            BoundValue::Content(content) if content.is_empty() => {
                Ok(vec![Item::Text(String::new())])
            }
            BoundValue::Content(content) => {
                let none = Variables::new();
                let tree = build_tree(|inner| self.execute(content, context, &none, inner))?;
                Ok(vec![Item::Node(NodeRef::new(Rc::new(tree), 0))])
            }
        }
    }

    fn arguments(&self, context: &Context, bindings: &[Binding]) -> Result<Variables> {
        let evaluate = |binding: &Binding| {
            Ok((binding.name.clone(), self.bound_value(context, &binding.value)?))
        };
        bindings.iter().map(evaluate).collect()
    }

    /// Applies the best template to a node, or else the built-in ones.
    fn apply(
        &self,
        node: &NodeRef,
        position: usize,
        size: usize,
        arguments: Variables,
        writer: &mut Writer,
    ) -> Result<()> {
        let item = Item::Node(node.clone());
        let none = Variables::new();
        let context = Context { position, size, ..self.context(&item, &none) };
        let mut best = None;
        for template in &self.stylesheet.templates {
            let Some(pattern) = &template.pattern else { continue };
            let is_better = best.map_or(true, |(priority, _)| template.priority >= priority);
            if is_better && context.matches(node, pattern)? {
                best = Some((template.priority, template));
            }
        }
        if let Some((_, template)) = best {
            return self.execute(&template.content, &context, &arguments, writer);
        }
        if node.attribute.is_some() || matches!(node.node().kind, Kind::Text(_)) {
            writer.text(&node.string_value(), false);
            return Ok(());
        }
        let children = &node.node().children;
        for (index, &child) in children.iter().enumerate() {
            let child = NodeRef::new(node.tree.clone(), child);
            self.apply(&child, index + 1, children.len(), Variables::new(), writer)?;
        }
        Ok(())
    }

    /// `arguments` are those for the parameters of a template.
    fn execute(
        &self,
        content: &[Instruction],
        context: &Context,
        arguments: &Variables,
        writer: &mut Writer,
    ) -> Result<()> {
        let mut variables = context.variables.clone();
        for instruction in content {
            let context = Context { variables: &variables, ..*context };
            let bound = match instruction {
                Instruction::Variable(binding) => {
                    Some((&binding.name, self.bound_value(&context, &binding.value)?))
                }
                Instruction::Parameter(binding) => {
                    let value = match arguments.get(&binding.name) {
                        Some(value) => value.clone(),
                        None => self.bound_value(&context, &binding.value)?,
                    };
                    Some((&binding.name, value))
                }
                _ => {
                    self.execute_one(instruction, &context, writer)?;
                    None
                }
            };
            if let Some((name, value)) = bound {
                variables.insert(name.clone(), value);
            }
        }
        Ok(())
    }

    fn execute_one(
        &self,
        instruction: &Instruction,
        context: &Context,
        writer: &mut Writer,
    ) -> Result<()> {
        let none = Variables::new();
        match instruction {
            Instruction::Text(text, is_raw) => writer.text(text, *is_raw),
            Instruction::ValueOf(select, is_raw) => {
                writer.text(&joined_text(&context.eval(select)?), *is_raw);
            }
            Instruction::CopyOf(select) => {
                for item in context.eval(select)? {
                    match item {
                        Item::Node(node) => writer.copy(&node),
                        other => writer.text(&other.to_text(), false),
                    }
                }
            }
            Instruction::Element { name, namespace, attributes, content } => {
                let evaluate = |(name, value): &(String, ValueTemplate)| {
                    Ok((name.clone(), expand(value, context)?))
                };
                let attributes = attributes.iter().map(evaluate).collect::<Result<_>>()?;
                writer.start(name, namespace, attributes);
                self.execute(content, context, &none, writer)?;
                writer.end();
            }
            Instruction::Attribute(name, content) => {
                let name = expand(name, context)?;
                let value = build_tree(|inner| self.execute(content, context, &none, inner))?;
                writer.attribute(name, value.string_value(0))?;
            }
            Instruction::Choose(branches) => {
                for (test, content) in branches {
                    let is_chosen = test.as_ref().map_or(Ok(true), |test| context.test(test));
                    if is_chosen? {
                        return self.execute(content, context, &none, writer);
                    }
                }
            }
            Instruction::ForEach(select, keys, content) => {
                let items = sorted(context, context.eval(select)?, keys)?;
                for (index, item) in items.iter().enumerate() {
                    let context = context.at(item, index + 1, items.len());
                    self.execute(content, &context, &none, writer)?;
                }
            }
            Instruction::ApplyTemplates(select, keys, bindings) => {
                let items = sorted(context, context.eval(select)?, keys)?;
                for (index, item) in items.iter().enumerate() {
                    let arguments = self.arguments(context, bindings)?;
                    let node = context.at(item, 1, 1).node()?;
                    self.apply(&node, index + 1, items.len(), arguments, writer)?;
                }
            }
            Instruction::CallTemplate(name, bindings) => {
                let mut templates = self.stylesheet.templates.iter();
                let template = templates.find(|template| template.name.as_ref() == Some(name));
                let template = template.ok_or_else(|| format!("no template is named {name}"))?;
                let arguments = self.arguments(context, bindings)?;
                let context = Context { variables: &none, ..*context };
                self.execute(&template.content, &context, &arguments, writer)?;
            }
            Instruction::Variable(_) | Instruction::Parameter(_) => {}
        }
        Ok(())
    }
}

fn expand(template: &ValueTemplate, context: &Context) -> Result<String> {
    let expand = |part: &TemplatePart| match part {
        TemplatePart::Text(text) => Ok(text.clone()),
        TemplatePart::Expression(expression) => Ok(joined_text(&context.eval(expression)?)),
    };
    template.iter().map(expand).collect()
}

/// Shows at most three of too many items, as `CardinalityChecker.depictSequenceStart` does.
fn key_text(items: &[Item]) -> Result<String> {
    if items.len() < 2 {
        return single_text(items);
    }
    let mut shown: Vec<String> = items.iter().take(3).map(Item::depict).collect();
    if items.len() > 3 {
        shown.push("...".to_owned());
    }
    Err(format!("{SORT_ERROR} ({}) ", shown.join(", ")))
}

/// `xsl:sort`: missing and unreadable numbers come first.
fn sorted(context: &Context, items: Sequence, keys: &[SortKey]) -> Result<Sequence> {
    let mut rows = Vec::new();
    for (index, item) in items.iter().enumerate() {
        let context = context.at(item, index + 1, items.len());
        let values = keys.iter().map(|key| key_text(&context.eval(&key.select)?));
        rows.push((values.collect::<Result<Vec<_>>>()?, item.clone()));
    }
    let number = |text: &str| Item::Text(text.to_owned()).to_number();
    let compare = |key: &SortKey, a: &str, b: &str| {
        let order = if key.is_numeric {
            let (a, b) = (number(a), number(b));
            a.partial_cmp(&b).unwrap_or_else(|| b.is_nan().cmp(&a.is_nan()))
        } else {
            compare_strings(a, b)
        };
        if key.is_descending { order.reverse() } else { order }
    };
    rows.sort_by(|(a, _), (b, _)| {
        let orders = keys.iter().zip(a.iter().zip(b)).map(|(key, (a, b))| compare(key, a, b));
        orders.fold(Ordering::Equal, Ordering::then)
    });
    Ok(rows.into_iter().map(|(_, item)| item).collect())
}
