//! Port of `xml/XPathFind`: `xpathFind`.

use std::io::Error;

use roxmltree::{Document, Node};

use super::syntax_error::SyntaxError;
use super::xpath1::{select, Place, Selection};
use super::{missing, Run};
use crate::cli::Stop;
use crate::java::{JavaException, LINE_END};
use crate::project::absolute_path;

const READER_CALLERS: [&str; 2] = [
    "org.dom4j.io.SAXReader.read(SAXReader.java:374)",
    "edu.umd.cs.findbugs.xml.XPathFind.main(XPathFind.java:70)",
];

pub fn main(_run: &Run, args: &[String]) -> Result<i32, Stop> {
    let [file, expression] = args else {
        let usage = "Usage: edu.umd.cs.findbugs.xml.XPathFind: <filename> <xpath expression>";
        return Err(Stop::Exit(1, format!("{usage}{LINE_END}")));
    };
    let unsupported = |reason: String| Stop::Unsupported(format!("cannot search {file}: {reason}"));
    let text = std::fs::read_to_string(file).or_else(|error| Err(unreadable(file, &error)?))?;
    let document = Document::parse(&text)
        .or_else(|error| Err(malformed(file, &SyntaxError::new(&text, &error))?))?;
    let selected = select(document.root(), expression).map_err(|reason| {
        if expression.ends_with('[') { unfinished(expression) } else { unsupported(reason) }
    })?;
    match selected {
        Selection::Places(places) => {
            places.into_iter().for_each(|place| print!("{}", describe(place)));
            Ok(0)
        }
        Selection::Value(class) => Err(no_node(class)),
    }
}

/// The original casts whatever the expression returns.
fn no_node(class: &str) -> Stop {
    let message = format!(
        "class java.lang.{class} cannot be cast to class org.dom4j.Node (java.lang.{class} is in \
         module java.base of loader 'bootstrap'; org.dom4j.Node is in unnamed module of loader 'app')"
    );
    let find = "edu.umd.cs.findbugs.xml.XPathFind.find(XPathFind.java:53)";
    let main = "edu.umd.cs.findbugs.xml.XPathFind.main(XPathFind.java:92)";
    Stop::Uncaught(JavaException::new("java.lang.ClassCastException", &message, &[find, main]))
}

/// The expression ends where a predicate should start.
fn unfinished(expression: &str) -> Stop {
    let message = format!("Invalid XPath expression: {expression} Unexpected ''");
    Stop::Uncaught(JavaException::new("org.dom4j.InvalidXPathException", &message, &[
        "org.dom4j.xpath.DefaultXPath.parse(DefaultXPath.java:355)",
        "org.dom4j.xpath.DefaultXPath.<init>(DefaultXPath.java:59)",
        "org.dom4j.DocumentFactory.createXPath(DocumentFactory.java:222)",
        "org.dom4j.tree.AbstractNode.createXPath(AbstractNode.java:202)",
        "org.dom4j.tree.AbstractNode.selectNodes(AbstractNode.java:159)",
        "edu.umd.cs.findbugs.xml.XMLUtil.selectNodes(XMLUtil.java:38)",
        "edu.umd.cs.findbugs.xml.XPathFind.find(XPathFind.java:52)",
        "edu.umd.cs.findbugs.xml.XPathFind.main(XPathFind.java:92)",
    ]))
}

/// What `new File(file).getAbsolutePath()` gives.
fn absolute(file: &str) -> Result<String, Stop> {
    absolute_path(file).map_err(|error| Stop::Unsupported(format!("cannot read {file}: {error}")))
}

fn malformed(file: &str, error: &SyntaxError) -> Result<Stop, Stop> {
    const PARSER: [&str; 9] = [
        "java.xml/com.sun.org.apache.xerces.internal.impl.XMLDocumentScannerImpl.next(XMLDocumentScannerImpl.java:605)",
        "java.xml/com.sun.org.apache.xerces.internal.impl.XMLNSDocumentScannerImpl.next(XMLNSDocumentScannerImpl.java:112)",
        "java.xml/com.sun.org.apache.xerces.internal.impl.XMLDocumentFragmentScannerImpl.scanDocument(XMLDocumentFragmentScannerImpl.java:534)",
        "java.xml/com.sun.org.apache.xerces.internal.parsers.XML11Configuration.parse(XML11Configuration.java:888)",
        "java.xml/com.sun.org.apache.xerces.internal.parsers.XML11Configuration.parse(XML11Configuration.java:824)",
        "java.xml/com.sun.org.apache.xerces.internal.parsers.XMLParser.parse(XMLParser.java:141)",
        "java.xml/com.sun.org.apache.xerces.internal.parsers.AbstractSAXParser.parse(AbstractSAXParser.java:1216)",
        "java.xml/com.sun.org.apache.xerces.internal.jaxp.SAXParserImpl$JAXPSAXParser.parse(SAXParserImpl.java:635)",
        "org.dom4j.io.SAXReader.read(SAXReader.java:494)",
    ];
    if !error.is_exact() {
        return Err(Stop::Unsupported(format!("cannot search {file}: {}", error.message())));
    }
    let path = absolute(file)?.replace('\\', "/");
    let system_id = format!("file:///{}", path.trim_start_matches('/'));
    let cause = error.exception(Some(&system_id)).called_by(&PARSER);
    let message =
        format!("Error on line {} of document {system_id} : {}", error.line, error.message());
    let frame = "org.dom4j.io.SAXReader.read(SAXReader.java:511)";
    let exception = JavaException::new("org.dom4j.DocumentException", &message, &[frame]);
    Ok(Stop::Uncaught(exception.caused_by(cause).called_by(&READER_CALLERS)))
}

fn unreadable(file: &str, error: &Error) -> Result<Stop, Stop> {
    const PARSER: [&str; 10] = [
        "java.base/sun.net.www.protocol.file.FileURLConnection.connect(FileURLConnection.java:86)",
        "java.base/sun.net.www.protocol.file.FileURLConnection.getInputStream(FileURLConnection.java:184)",
        "java.xml/com.sun.org.apache.xerces.internal.impl.XMLEntityManager.setupCurrentEntity(XMLEntityManager.java:652)",
        "java.xml/com.sun.org.apache.xerces.internal.impl.XMLVersionDetector.determineDocVersion(XMLVersionDetector.java:150)",
        "java.xml/com.sun.org.apache.xerces.internal.parsers.XML11Configuration.parse(XML11Configuration.java:860)",
        "java.xml/com.sun.org.apache.xerces.internal.parsers.XML11Configuration.parse(XML11Configuration.java:824)",
        "java.xml/com.sun.org.apache.xerces.internal.parsers.XMLParser.parse(XMLParser.java:141)",
        "java.xml/com.sun.org.apache.xerces.internal.parsers.AbstractSAXParser.parse(AbstractSAXParser.java:1216)",
        "java.xml/com.sun.org.apache.xerces.internal.jaxp.SAXParserImpl$JAXPSAXParser.parse(SAXParserImpl.java:635)",
        "org.dom4j.io.SAXReader.read(SAXReader.java:494)",
    ];
    let cause = missing::of_stream(&absolute(file)?, error)?.called_by(&PARSER);
    let frame = "org.dom4j.io.SAXReader.read(SAXReader.java:513)";
    let exception = JavaException::new("org.dom4j.DocumentException", cause.message(), &[frame]);
    Ok(Stop::Uncaught(exception.caused_by(cause).called_by(&READER_CALLERS)))
}

fn describe(Place(node, attribute): Place) -> String {
    if let Some(attribute) = attribute.and_then(|index| node.attributes().nth(index)) {
        return format!("Attribute: {}={}{LINE_END}", attribute.name(), attribute.value());
    }
    if !node.is_element() {
        return String::new();
    }
    let name = node.tag_name();
    let prefix = name.namespace().and_then(|uri| node.lookup_prefix(uri));
    let prefix = prefix.map(|prefix| format!("{prefix}:")).unwrap_or_default();
    let texts = node.children().filter(Node::is_text).filter_map(|child| child.text());
    let text: String = texts.collect();
    let mut out = format!(
        "Element: {prefix}{}{LINE_END}\tText: {text}{LINE_END}\tAttributes:{LINE_END}",
        name.name()
    );
    for attribute in node.attributes() {
        out += &format!("\t\t{}={}{LINE_END}", attribute.name(), attribute.value());
    }
    out
}
