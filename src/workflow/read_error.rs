//! What the original throws when it cannot read a report.

use std::io::Error;
use std::path::Path;

use super::syntax_error::SyntaxError;
use crate::bugs::Malformed;
use crate::cli::Stop;
use crate::java::JavaException;
use crate::project::java_path;

/// Where a report comes from.
#[derive(Clone, Copy)]
pub enum Source<'a> {
    File(&'a str),
    Input,
}

#[derive(Debug)]
pub struct ReadError {
    /// With the frames down to `readXML`, as far as they are known.
    pub exception: JavaException,
    /// Whether all frames are known.
    is_exact: bool,
}

/// Below the scanner.
const PARSER_CALLERS: [&str; 8] = [
    "java.xml/com.sun.org.apache.xerces.internal.impl.XMLDocumentScannerImpl.next(XMLDocumentScannerImpl.java:605)",
    "java.xml/com.sun.org.apache.xerces.internal.impl.XMLDocumentFragmentScannerImpl.scanDocument(XMLDocumentFragmentScannerImpl.java:534)",
    "java.xml/com.sun.org.apache.xerces.internal.parsers.XML11Configuration.parse(XML11Configuration.java:888)",
    "java.xml/com.sun.org.apache.xerces.internal.parsers.XML11Configuration.parse(XML11Configuration.java:824)",
    "java.xml/com.sun.org.apache.xerces.internal.parsers.XMLParser.parse(XMLParser.java:141)",
    "java.xml/com.sun.org.apache.xerces.internal.parsers.AbstractSAXParser.parse(AbstractSAXParser.java:1216)",
    "java.xml/com.sun.org.apache.xerces.internal.jaxp.SAXParserImpl$JAXPSAXParser.parse(SAXParserImpl.java:635)",
    "edu.umd.cs.findbugs.SortedBugCollection.doReadXML(SortedBugCollection.java:367)",
];

const WRONG_ROOT: [&str; 7] = [
    "edu.umd.cs.findbugs.SAXBugCollectionHandler.startElement(SAXBugCollectionHandler.java:180)",
    "java.xml/com.sun.org.apache.xerces.internal.parsers.AbstractSAXParser.startElement(AbstractSAXParser.java:510)",
    "java.xml/com.sun.org.apache.xerces.internal.impl.dtd.XMLDTDValidator.startElement(XMLDTDValidator.java:731)",
    "java.xml/com.sun.org.apache.xerces.internal.impl.XMLDocumentFragmentScannerImpl.scanStartElement(XMLDocumentFragmentScannerImpl.java:1397)",
    "java.xml/com.sun.org.apache.xerces.internal.impl.XMLDocumentScannerImpl$ContentDriver.scanRootElementHook(XMLDocumentScannerImpl.java:1292)",
    "java.xml/com.sun.org.apache.xerces.internal.impl.XMLDocumentFragmentScannerImpl$FragmentContentDriver.next(XMLDocumentFragmentScannerImpl.java:3063)",
    "java.xml/com.sun.org.apache.xerces.internal.impl.XMLDocumentScannerImpl$PrologDriver.next(XMLDocumentScannerImpl.java:836)",
];

const SAX_LINE: u32 = 377;

impl<'a> Source<'a> {
    pub fn file(self) -> Option<&'a str> {
        match self {
            Self::File(file) => Some(file),
            Self::Input => None,
        }
    }

    /// Wraps an exception of the parser as `doReadXML` and `readXML` do.
    fn wrap(self, message: &str, line: u32, cause: JavaException) -> JavaException {
        const DO_READ: &str = "edu.umd.cs.findbugs.SortedBugCollection.doReadXML(SortedBugCollection.java:335)";
        const FAILED: &str = "edu.umd.cs.findbugs.SortedBugCollection.readXML(SortedBugCollection.java:279)";
        const OF_NAME: &str = "edu.umd.cs.findbugs.SortedBugCollection.readXML(SortedBugCollection.java:260)";
        const OF_FILE: [&str; 3] = [
            "edu.umd.cs.findbugs.SortedBugCollection.readXML(SortedBugCollection.java:311)",
            "edu.umd.cs.findbugs.SortedBugCollection.readXML(SortedBugCollection.java:275)",
            OF_NAME,
        ];
        const OF_INPUT: [&str; 1] =
            ["edu.umd.cs.findbugs.SortedBugCollection.readXML(SortedBugCollection.java:321)"];
        const CLASS: &str = "org.dom4j.DocumentException";
        let frame =
            format!("edu.umd.cs.findbugs.SortedBugCollection.doReadXML(SortedBugCollection.java:{line})");
        let cause = cause.called_by(&[DO_READ]);
        let with_frames = |message: &str, callers: &[&str]| {
            let exception = JavaException::new(CLASS, message, &[&frame, DO_READ]);
            exception.caused_by(cause.clone()).called_by(callers)
        };
        match self {
            Self::Input => with_frames(message, &OF_INPUT),
            Self::File(file) => {
                let file = java_path(Path::new(file));
                let file = file.display();
                let preposition = if line == SAX_LINE { "" } else { " of " };
                let inner = with_frames(&format!("{message}{preposition}{file}"), &OF_FILE);
                let outer = format!("Failing reading {file}");
                JavaException::new(CLASS, &outer, &[FAILED, OF_NAME]).caused_by(inner)
            }
        }
    }

    fn sax_message(self) -> &'static str {
        match self {
            Self::File(_) => "Sax error while parsing ",
            Self::Input => "Sax error ",
        }
    }
}

impl ReadError {
    pub fn exact(exception: JavaException) -> Self {
        Self { exception, is_exact: true }
    }

    pub fn unpacking(error: Error) -> Self {
        let exception = JavaException::new("java.io.IOException", &error.to_string(), &[]);
        Self { exception, is_exact: false }
    }

    pub fn without_bugs() -> Self {
        Self::exact(JavaException::new(
            "java.io.IOException",
            "XML does not contain saved bug data",
            &[
                "edu.umd.cs.findbugs.SortedBugCollection.checkInputStream(SortedBugCollection.java:801)",
                "edu.umd.cs.findbugs.SortedBugCollection.doReadXML(SortedBugCollection.java:333)",
                "edu.umd.cs.findbugs.SortedBugCollection.readXML(SortedBugCollection.java:321)",
            ],
        ))
    }

    pub fn syntax(text: &str, error: &roxmltree::Error, source: Source) -> Self {
        let error = SyntaxError::new(text, error);
        let message = format!("Parse error at line {} : {}", error.line, error.column);
        let cause = error.exception(None).called_by(&PARSER_CALLERS);
        Self { exception: source.wrap(&message, 370, cause), is_exact: error.is_exact() }
    }

    pub fn wrong_root(name: &str, source: Source) -> Self {
        let message = format!("Invalid top-level element (expected BugCollection, saw {name})");
        let cause = JavaException::new("org.xml.sax.SAXException", &message, &WRONG_ROOT);
        Self::exact(source.wrap(source.sax_message(), SAX_LINE, cause.called_by(&PARSER_CALLERS)))
    }

    /// The frames depend on the element and on what the parser has read ahead.
    pub fn malformed(malformed: Malformed, source: Source) -> Self {
        let exception = match malformed {
            Malformed::Unchecked(class, message) => JavaException::new(class, &message, &[]),
            Malformed::Content(message) => {
                let cause = JavaException::new("org.xml.sax.SAXException", &message, &[]);
                source.wrap(source.sax_message(), SAX_LINE, cause)
            }
        };
        Self { exception, is_exact: false }
    }

    /// For a program that does not catch it and calls `readXML` in `caller`.
    pub fn uncaught(self, caller: &str) -> Stop {
        if self.is_exact {
            return Stop::Uncaught(self.exception.called_by(&[caller]));
        }
        let mut innermost = &self.exception;
        while let Some(cause) = &innermost.cause {
            innermost = cause;
        }
        Stop::Unsupported(format!("{}: {}", self.exception.text, innermost.text))
    }
}
