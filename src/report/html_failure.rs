//! How `color.xsl` fails: it sorts bugs by the name of their class, but some have several.

use std::io::{Error, ErrorKind};

use crate::java::JavaException;
use crate::xslt::{self, SORT_ERROR};

pub enum Failure {
    /// The original could do it.
    Unsupported(Error),
    /// The original fails as well.
    Thrown {
        /// The part of the page before the error.
        written: String,
        /// What Saxon prints at once.
        message: String,
        /// With the frames down to `HTMLBugReporter.finish`.
        exception: JavaException,
    },
}

const LOCATION: &str = "Type error evaluating ((./Class)/@classname) at char 6 in expression in \
    xsl:sort/@select on line 295 column 43 of color.xsl:\n";
const TEMPLATE: &str = "\nIn template generateWarningTable on line 282 column 43 of color.xsl:\n";

const FRAMES: [&str; 30] = [
    "net.sf.saxon.expr.Expression.typeError(Expression.java:1480)",
    "net.sf.saxon.expr.SingletonAtomizer$SingletonAtomizerElaborator.lambda$elaborateForItem$0(SingletonAtomizer.java:412)",
    "net.sf.saxon.expr.sort.SortExpression.evaluateSortKey(SortExpression.java:433)",
    "net.sf.saxon.expr.sort.SortedIterator.buildArray(SortedIterator.java:218)",
    "net.sf.saxon.expr.sort.SortedIterator.doSort(SortedIterator.java:264)",
    "net.sf.saxon.expr.sort.SortedIterator.next(SortedIterator.java:152)",
    "net.sf.saxon.om.FocusTrackingIterator.next(FocusTrackingIterator.java:72)",
    "net.sf.saxon.trans.Mode.applyTemplates(Mode.java:480)",
    "net.sf.saxon.expr.instruct.ApplyTemplates$ApplyTemplatesElaborator.lambda$elaborateForPush$1(ApplyTemplates.java:655)",
    "net.sf.saxon.expr.instruct.Choose$ChooseExprElaborator.lambda$elaborateForPush$11(Choose.java:1182)",
    "net.sf.saxon.expr.instruct.Block$BlockElaborator.lambda$elaborateForPush$4(Block.java:895)",
    "net.sf.saxon.expr.instruct.FixedElement$FixedElementElaborator.lambda$elaborateForPush$0(FixedElement.java:641)",
    "net.sf.saxon.expr.instruct.Block$BlockElaborator.lambda$elaborateForPush$4(Block.java:895)",
    "net.sf.saxon.expr.instruct.NamedTemplate.expand(NamedTemplate.java:247)",
    "net.sf.saxon.expr.instruct.CallTemplate$CallTemplateElaborator.lambda$elaborateForPush$1(CallTemplate.java:633)",
    "net.sf.saxon.expr.LetExpression$LetExprElaborator.lambda$elaborateForPush$6(LetExpression.java:960)",
    "net.sf.saxon.expr.instruct.ForEach$ForEachElaborator.lambda$elaborateForPush$5(ForEach.java:813)",
    "net.sf.saxon.expr.instruct.Block$BlockElaborator.lambda$elaborateForPush$4(Block.java:895)",
    "net.sf.saxon.expr.instruct.FixedElement$FixedElementElaborator.lambda$elaborateForPush$0(FixedElement.java:641)",
    "net.sf.saxon.expr.LetExpression$LetExprElaborator.lambda$elaborateForPush$6(LetExpression.java:960)",
    "net.sf.saxon.expr.instruct.Block$BlockElaborator.lambda$elaborateForPush$1(Block.java:853)",
    "net.sf.saxon.expr.instruct.FixedElement$FixedElementElaborator.lambda$elaborateForPush$0(FixedElement.java:641)",
    "net.sf.saxon.expr.instruct.TemplateRule.applyLeavingTail(TemplateRule.java:376)",
    "net.sf.saxon.trans.Mode.handleRuleNotNull(Mode.java:587)",
    "net.sf.saxon.trans.Mode.applyTemplates(Mode.java:521)",
    "net.sf.saxon.trans.XsltController.applyTemplates(XsltController.java:684)",
    "net.sf.saxon.s9api.AbstractXsltTransformer.applyTemplatesToSource(AbstractXsltTransformer.java:431)",
    "net.sf.saxon.s9api.XsltTransformer.transform(XsltTransformer.java:359)",
    "net.sf.saxon.jaxp.TransformerImpl.transform(TransformerImpl.java:75)",
    "edu.umd.cs.findbugs.HTMLBugReporter.finish(HTMLBugReporter.java:80)",
];

impl Failure {
    /// `is_color` if it is the bundled `color.xsl`.
    pub fn new(name: &str, is_color: bool, failure: xslt::Failure) -> Self {
        let xslt::Failure { reason, written } = failure;
        if is_color && reason.starts_with(SORT_ERROR) {
            let class = "net.sf.saxon.trans.XPathException";
            let exception = JavaException::new(class, &reason, &FRAMES);
            let message = format!("{LOCATION}  {}{TEMPLATE}", wrap(&format!("XTTE1020  {reason}")));
            return Self::Thrown { written, message, exception };
        }
        let message = format!("cannot use the stylesheet {name}: {reason}");
        Self::Unsupported(Error::new(ErrorKind::Unsupported, message))
    }
}

/// `StandardErrorReporter.wordWrap`
fn wrap(message: &str) -> String {
    let characters: Vec<char> = message.chars().take(1000).collect();
    if characters.len() > 100 {
        let end = (0..=90).rev().find(|&index| characters[index] == ' ').unwrap_or(0);
        if end > 10 {
            let first: String = characters[..end].iter().collect();
            let rest: String = characters[end + 1..].iter().collect();
            return format!("{first}\n  {}", wrap(&rest));
        }
    }
    characters.into_iter().collect()
}
