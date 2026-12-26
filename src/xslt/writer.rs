//! What the instructions of a stylesheet write to.

use super::output::Output;
use super::tree::{Attributes, Kind, NodeRef, Tree, TreeBuilder};
use super::xpath::Result;

/// Delays start tags until all attributes are known.
pub struct Writer<'a> {
    output: &'a mut dyn Output,
    started: Option<(String, String, Attributes)>,
}

impl<'a> Writer<'a> {
    pub fn new(output: &'a mut dyn Output) -> Self {
        Self { output, started: None }
    }

    pub fn start(&mut self, name: &str, namespace: &str, attributes: Attributes) {
        self.flush();
        self.started = Some((name.to_owned(), namespace.to_owned(), attributes));
    }

    /// Replaces an attribute of the same name.
    pub fn attribute(&mut self, name: String, value: String) -> Result<()> {
        let (.., attributes) = self
            .started
            .as_mut()
            .ok_or_else(|| format!("the attribute {name} comes too late for an element"))?;
        match attributes.iter_mut().find(|(other, _)| *other == name) {
            Some(attribute) => attribute.1 = value,
            None => attributes.push((name, value)),
        }
        Ok(())
    }

    pub fn text(&mut self, text: &str, is_raw: bool) {
        if !text.is_empty() {
            self.flush();
            self.output.text(text, is_raw);
        }
    }

    pub fn end(&mut self) {
        self.flush();
        self.output.end();
    }

    /// `xsl:copy-of`
    pub fn copy(&mut self, node: &NodeRef) {
        match &node.node().kind {
            Kind::Document => self.copy_children(node),
            Kind::Text(text) => self.text(text, false),
            Kind::Element { name, namespace, attributes } => {
                self.start(name, namespace, attributes.clone());
                self.copy_children(node);
                self.end();
            }
        }
    }

    fn copy_children(&mut self, node: &NodeRef) {
        for &child in &node.node().children {
            self.copy(&NodeRef::new(node.tree.clone(), child));
        }
    }

    fn flush(&mut self) {
        if let Some((name, namespace, attributes)) = self.started.take() {
            self.output.start(&name, &namespace, &attributes);
        }
    }
}

/// Collects what is written in a new document.
pub fn build_tree(write: impl FnOnce(&mut Writer) -> Result<()>) -> Result<Tree> {
    let mut builder = TreeBuilder::default();
    let mut writer = Writer::new(&mut builder);
    write(&mut writer)?;
    writer.flush();
    Ok(builder.tree)
}
