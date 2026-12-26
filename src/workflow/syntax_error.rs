//! What Java's XML parser throws for text that is not XML.

use roxmltree::Error;

use crate::java::JavaException;

const FATAL_ERROR: [&str; 5] = [
    "java.xml/com.sun.org.apache.xerces.internal.util.ErrorHandlerWrapper.createSAXParseException(ErrorHandlerWrapper.java:204)",
    "java.xml/com.sun.org.apache.xerces.internal.util.ErrorHandlerWrapper.fatalError(ErrorHandlerWrapper.java:178)",
    "java.xml/com.sun.org.apache.xerces.internal.impl.XMLErrorReporter.reportError(XMLErrorReporter.java:400)",
    "java.xml/com.sun.org.apache.xerces.internal.impl.XMLErrorReporter.reportError(XMLErrorReporter.java:327)",
    "java.xml/com.sun.org.apache.xerces.internal.impl.XMLScanner.reportFatalError(XMLScanner.java:1465)",
];

/// Without the frames below the scanner.
pub struct SyntaxError {
    pub line: u32,
    pub column: u32,
    message: String,
    frames: Vec<String>,
}

impl SyntaxError {
    pub fn new(text: &str, error: &Error) -> Self {
        const PROLOG: &str = "java.xml/com.sun.org.apache.xerces.internal.impl.XMLDocumentScannerImpl$PrologDriver.next(XMLDocumentScannerImpl.java:";
        const CONTENT: &str = "java.xml/com.sun.org.apache.xerces.internal.impl.XMLDocumentFragmentScannerImpl";
        let first = text.chars().next();
        let (line, column, message, frames) = match error {
            _ if first.is_none() => {
                (1, 1, "Premature end of file.".to_owned(), vec![format!("{PROLOG}1013)")])
            }
            _ if first.is_some_and(|c| c != '<' && !c.is_whitespace()) => {
                let message = "Content is not allowed in prolog.".to_owned();
                (1, 1, message, vec![format!("{PROLOG}978)")])
            }
            Error::UnexpectedCloseTag(open, _, position) => (
                position.row,
                position.col + 2,
                format!("The element type \"{open}\" must be terminated by the matching end-tag \"</{open}>\"."),
                vec![
                    format!("{CONTENT}.scanEndElement(XMLDocumentFragmentScannerImpl.java:1685)"),
                    format!("{CONTENT}$FragmentContentDriver.next(XMLDocumentFragmentScannerImpl.java:2883)"),
                ],
            ),
            _ => (0, 0, error.to_string(), Vec::new()),
        };
        Self { line, column, message, frames }
    }

    /// Whether the message and all frames are those of the original.
    pub fn is_exact(&self) -> bool {
        !self.frames.is_empty()
    }

    pub fn message(&self) -> &str {
        &self.message
    }

    /// `system_id` is where the text is from, if the parser was told.
    pub fn exception(&self, system_id: Option<&str>) -> JavaException {
        let Self { line, column, message, frames } = self;
        let place = system_id.map(|id| format!(" systemId: {id};")).unwrap_or_default();
        JavaException {
            text: format!(
                "org.xml.sax.SAXParseException;{place} lineNumber: {line}; columnNumber: {column}; {message}"
            ),
            frames: FATAL_ERROR.iter().map(|&frame| frame.to_owned()).chain(frames.clone()).collect(),
            ..JavaException::default()
        }
    }
}
