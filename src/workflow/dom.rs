//! The part of dom4j that `AddMessages` needs: a tree that can grow, and `XMLWriter` with
//! `OutputFormat.createPrettyPrint()`.

use roxmltree::Node as Parsed;

#[derive(Debug, Default)]
pub struct Element {
    pub name: String,
    pub attributes: Vec<(String, String)>,
    pub children: Vec<Node>,
}

#[derive(Debug)]
pub enum Node {
    Element(Element),
    Text(String),
    CData(String),
}

impl Element {
    pub fn of_parsed(node: Parsed) -> Self {
        let attributes = node.attributes();
        let children = node.children().filter_map(|child| {
            if child.is_element() {
                return Some(Node::Element(Self::of_parsed(child)));
            }
            child.text().map(|text| Node::Text(text.to_owned()))
        });
        Self {
            name: node.tag_name().name().to_owned(),
            attributes: attributes.map(|a| (a.name().to_owned(), a.value().to_owned())).collect(),
            children: children.collect(),
        }
    }

    pub fn add(&mut self, name: &str, attributes: &[(&str, &str)]) -> &mut Self {
        let attributes = attributes.iter().map(|&(name, value)| (name.to_owned(), value.to_owned()));
        self.children.push(Node::Element(Self {
            name: name.to_owned(),
            attributes: attributes.collect(),
            children: Vec::new(),
        }));
        match self.children.last_mut() {
            Some(Node::Element(added)) => added,
            _ => unreachable!("an element was just added"),
        }
    }

    /// Adds an element with a text. An empty text is none.
    pub fn add_with_text(&mut self, name: &str, text: &str) {
        let element = self.add(name, &[]);
        if !text.is_empty() {
            element.children.push(Node::Text(text.to_owned()));
        }
    }

    pub fn elements_mut(&mut self) -> impl Iterator<Item = &mut Element> {
        self.children.iter_mut().filter_map(|child| match child {
            Node::Element(element) => Some(element),
            _ => None,
        })
    }

    pub fn to_document(&self) -> String {
        let mut out = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\n".to_owned();
        self.write(&mut out, 0);
        out.push('\n');
        out
    }

    /// Mixed content does not occur.
    fn write(&self, out: &mut String, depth: usize) {
        *out += &format!("{}<{}", "  ".repeat(depth), self.name);
        for (name, value) in &self.attributes {
            *out += &format!(" {name}=\"{}\"", escape(value).replace('"', "&quot;"));
        }
        if self.children.is_empty() {
            out.push_str("/>");
            return;
        }
        out.push('>');
        // See `write_profile`: the elements inside are left out.
        let mut has_elements = self.name == "FindBugsProfile";
        for child in &self.children {
            match child {
                Node::Element(element) => {
                    has_elements = true;
                    out.push('\n');
                    element.write(out, depth + 1);
                }
                Node::Text(text) => {
                    let words = text.split([' ', '\t', '\n', '\r', '\x0c']);
                    let words: Vec<&str> = words.filter(|word| !word.is_empty()).collect();
                    *out += &escape(&words.join(" "));
                }
                Node::CData(text) => *out += &format!("<![CDATA[{text}]]>"),
            }
        }
        if has_elements {
            *out += &format!("\n{}", "  ".repeat(depth));
        }
        *out += &format!("</{}>", self.name);
    }
}

fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '&' => out.push_str("&amp;"),
            '\t' | '\n' | '\r' => out.push(c),
            c if c < ' ' => out += &format!("&#{};", u32::from(c)),
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn indents_elements_and_trims_texts() {
        let document = roxmltree::Document::parse("<a b='&quot;1'><c/></a>").unwrap();
        let mut root = Element::of_parsed(document.root_element());
        root.add_with_text("d", " x \n y<");
        root.add_with_text("e", "");
        let expected = "<a b=\"&quot;1\">\n  <c/>\n  <d>x y&lt;</d>\n  <e/>\n</a>\n";
        assert!(root.to_document().ends_with(expected));
    }
}
