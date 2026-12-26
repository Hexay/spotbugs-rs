//! What is wrong with a filter, and the exception that the original throws for it.

use crate::java::JavaException;

pub enum FilterError {
    /// A `SAXException`, or one of those whose frames are not ported.
    Content(String),
    /// The text of a value that should be a number, and the element that has it.
    Number(String, &'static str),
}

/// Below `parseMatcher`, for an element without content.
const HANDLER_CALLERS: [&str; 15] = [
    "edu.umd.cs.findbugs.SAXBugCollectionHandler.startElement(SAXBugCollectionHandler.java:335)",
    "java.xml/com.sun.org.apache.xerces.internal.parsers.AbstractSAXParser.startElement(AbstractSAXParser.java:510)",
    "java.xml/com.sun.org.apache.xerces.internal.parsers.AbstractXMLDocumentParser.emptyElement(AbstractXMLDocumentParser.java:183)",
    "java.xml/com.sun.org.apache.xerces.internal.impl.XMLDocumentFragmentScannerImpl.scanStartElement(XMLDocumentFragmentScannerImpl.java:1377)",
    "java.xml/com.sun.org.apache.xerces.internal.impl.XMLDocumentFragmentScannerImpl$FragmentContentDriver.next(XMLDocumentFragmentScannerImpl.java:2710)",
    "java.xml/com.sun.org.apache.xerces.internal.impl.XMLDocumentScannerImpl.next(XMLDocumentScannerImpl.java:605)",
    "java.xml/com.sun.org.apache.xerces.internal.impl.XMLDocumentFragmentScannerImpl.scanDocument(XMLDocumentFragmentScannerImpl.java:534)",
    "java.xml/com.sun.org.apache.xerces.internal.parsers.XML11Configuration.parse(XML11Configuration.java:888)",
    "java.xml/com.sun.org.apache.xerces.internal.parsers.XML11Configuration.parse(XML11Configuration.java:824)",
    "java.xml/com.sun.org.apache.xerces.internal.parsers.XMLParser.parse(XMLParser.java:141)",
    "java.xml/com.sun.org.apache.xerces.internal.parsers.AbstractSAXParser.parse(AbstractSAXParser.java:1216)",
    "java.xml/com.sun.org.apache.xerces.internal.jaxp.SAXParserImpl$JAXPSAXParser.parse(SAXParserImpl.java:635)",
    "edu.umd.cs.findbugs.filter.Filter.parse(Filter.java:237)",
    "edu.umd.cs.findbugs.filter.Filter.parse(Filter.java:211)",
    "edu.umd.cs.findbugs.filter.Filter.<init>(Filter.java:135)",
];

impl From<String> for FilterError {
    fn from(message: String) -> Self {
        Self::Content(message)
    }
}

impl FilterError {
    pub fn message(&self) -> String {
        match self {
            Self::Content(message) => message.clone(),
            Self::Number(text, _) => format!("For input string: \"{text}\""),
        }
    }

    /// With the frames down to the constructor of `Filter`.
    // TODO: runtime exceptions such as FilterException, and numbers that are wrong further on.
    pub fn exception(&self) -> JavaException {
        const WRAPPED: &str = "edu.umd.cs.findbugs.filter.Filter.<init>(Filter.java:137)";
        let message = self.message();
        let Self::Number(_, element) = self else {
            return JavaException::new("java.io.IOException", &message, &[WRAPPED]);
        };
        let (line, handler_line) = match *element {
            "Rank" => (50, 469),
            "Priority" => (48, 465),
            _ => (48, 467),
        };
        let matcher = format!("{element}Matcher");
        let frames = [
            "java.base/java.lang.NumberFormatException.forInputString(NumberFormatException.java:65)",
            "java.base/java.lang.Integer.parseInt(Integer.java:652)",
            "java.base/java.lang.Integer.parseInt(Integer.java:770)",
            &format!("edu.umd.cs.findbugs.filter.{matcher}.<init>({matcher}.java:{line})"),
            &format!("edu.umd.cs.findbugs.SAXBugCollectionHandler.parseMatcher(SAXBugCollectionHandler.java:{handler_line})"),
        ];
        let exception = JavaException::new("java.lang.NumberFormatException", &message, &frames);
        exception.called_by(&HANDLER_CALLERS)
    }
}
