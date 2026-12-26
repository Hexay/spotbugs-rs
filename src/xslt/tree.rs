//! Documents: the source of a transformation, and the values of variables with content.

use std::rc::Rc;

use roxmltree::Document;

use super::output::Output;

pub type Attributes = Vec<(String, String)>;

pub enum Kind {
    Document,
    Element { name: String, namespace: String, attributes: Attributes },
    Text(String),
}

pub struct TreeNode {
    pub kind: Kind,
    pub parent: Option<usize>,
    pub children: Vec<usize>,
    /// Zero in documents made by the stylesheet.
    number: usize,
}

/// Its nodes are in document order, and the first one is the document.
pub struct Tree(pub Vec<TreeNode>);

/// A node other than an attribute if `attribute` is `None`, else that attribute of the element.
#[derive(Clone)]
pub struct NodeRef {
    pub tree: Rc<Tree>,
    pub index: usize,
    pub attribute: Option<usize>,
}

impl Tree {
    /// Without text that is only white space: indentation, in the reports.
    pub fn parse(xml: &str) -> Result<Self, String> {
        let document = Document::parse(xml).map_err(|e| e.to_string())?;
        let mut builder = TreeBuilder::default();
        copy(document.root_element(), &mut builder);
        builder.tree.number_nodes();
        Ok(builder.tree)
    }

    pub fn string_value(&self, index: usize) -> String {
        match &self.0[index].kind {
            Kind::Text(text) => text.clone(),
            _ => self.0[index].children.iter().map(|&child| self.string_value(child)).collect(),
        }
    }

    /// The node and all below it.
    pub fn descendants(&self, index: usize, found: &mut Vec<usize>) {
        found.push(index);
        self.0[index].children.iter().for_each(|&child| self.descendants(child, found));
    }
}

fn copy(node: roxmltree::Node, builder: &mut TreeBuilder) {
    let attributes = node.attributes().map(|a| (a.name().to_owned(), a.value().to_owned()));
    let tag = node.tag_name();
    builder.start(tag.name(), tag.namespace().unwrap_or_default(), &attributes.collect());
    for child in node.children() {
        match child.text().filter(|_| child.is_text()) {
            Some(text) if text.trim().is_empty() => {}
            Some(text) => builder.text(text, false),
            None if child.is_element() => copy(child, builder),
            None => {}
        }
    }
    builder.end();
}

impl NodeRef {
    pub fn new(tree: Rc<Tree>, index: usize) -> Self {
        Self { tree, index, attribute: None }
    }

    pub fn node(&self) -> &TreeNode {
        &self.tree.0[self.index]
    }

    pub fn string_value(&self) -> String {
        match (&self.node().kind, self.attribute) {
            (Kind::Element { attributes, .. }, Some(index)) => attributes[index].1.clone(),
            _ => self.tree.string_value(self.index),
        }
    }

    pub fn attribute_name(&self) -> Option<&str> {
        match &self.node().kind {
            Kind::Element { attributes, .. } => Some(&attributes[self.attribute?].0),
            _ => None,
        }
    }

    /// In document order.
    pub fn position(&self) -> (usize, usize, Option<usize>) {
        (Rc::as_ptr(&self.tree) as usize, self.index, self.attribute)
    }

    pub fn parent(&self) -> Option<Self> {
        let index = if self.attribute.is_some() { Some(self.index) } else { self.node().parent };
        index.map(|index| Self::new(self.tree.clone(), index))
    }

    /// `generate-id()` for a node of the source.
    pub fn generated_id(&self) -> String {
        format!("d1e{}", self.node().number)
    }
}

impl Tree {
    /// Numbers the nodes as in a `TinyTree`. There an element with nothing but text is a single
    /// node, and long lists of siblings contain extra nodes that point to the parent.
    fn number_nodes(&mut self) {
        const SIBLINGS_WITHOUT_POINTER: usize = 10;
        let mut siblings = vec![0; self.0.len()];
        let mut number = 0;
        for index in 0..self.0.len() {
            let is_text = matches!(self.0[index].kind, Kind::Text(_));
            if let Some(parent) = self.0[index].parent {
                if !is_text && siblings[parent] > SIBLINGS_WITHOUT_POINTER {
                    siblings[parent] = 0;
                    number += 1;
                }
                siblings[parent] += 1;
                if !(is_text && self.0[parent].children.len() == 1) {
                    number += 1;
                }
            }
            self.0[index].number = number;
        }
    }
}

pub struct TreeBuilder {
    pub tree: Tree,
    current: usize,
}

impl Default for TreeBuilder {
    fn default() -> Self {
        Self { tree: Tree(vec![TreeNode::new(Kind::Document, None)]), current: 0 }
    }
}

impl TreeNode {
    fn new(kind: Kind, parent: Option<usize>) -> Self {
        Self { kind, parent, children: Vec::new(), number: 0 }
    }
}

impl TreeBuilder {
    fn add(&mut self, kind: Kind) -> usize {
        let index = self.tree.0.len();
        self.tree.0.push(TreeNode::new(kind, Some(self.current)));
        self.tree.0[self.current].children.push(index);
        index
    }
}

impl Output for TreeBuilder {
    fn start(&mut self, name: &str, namespace: &str, attributes: &Attributes) {
        self.current = self.add(Kind::Element {
            name: name.to_owned(),
            namespace: namespace.to_owned(),
            attributes: attributes.clone(),
        });
    }

    /// Adjacent texts become one node.
    fn text(&mut self, text: &str, _is_raw: bool) {
        let last = self.tree.0[self.current].children.last().copied();
        if let Some(Kind::Text(before)) = last.map(|index| &mut self.tree.0[index].kind) {
            before.push_str(text);
        } else {
            self.add(Kind::Text(text.to_owned()));
        }
    }

    fn end(&mut self) {
        self.current = self.tree.0[self.current].parent.unwrap_or_default();
    }
}
