//! The XML parser of the JDK, as far as its messages show.

use roxmltree::{Document, Error};

/// The error has the words of Xerces for the usual mistakes.
pub fn parse_xml(text: &str) -> Result<Document<'_>, String> {
    let text = text.trim_start_matches('\u{FEFF}');
    Document::parse(text).map_err(|error| match error {
        Error::UnexpectedCloseTag(expected, ..) => format!(
            "The element type \"{expected}\" must be terminated by the matching end-tag \"</{expected}>\"."
        ),
        Error::NoRootNode if text.trim().is_empty() => "Premature end of file.".to_owned(),
        Error::UnclosedRootNode | Error::UnexpectedEndOfStream => {
            "XML document structures must start and end within the same entity.".to_owned()
        }
        Error::DtdDetected => "DOCTYPE is disallowed when the feature \
            \"http://apache.org/xml/features/disallow-doctype-decl\" set to true."
            .to_owned(),
        Error::UnknownEntityReference(name, _) => {
            format!("The entity \"{name}\" was referenced, but not declared.")
        }
        Error::UnknownToken(position) if position.row == 1 && !text.starts_with('<') => {
            "Content is not allowed in prolog.".to_owned()
        }
        other => other.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::parse_xml;

    #[test]
    fn explains_mistakes_like_xerces() {
        let error = |text| parse_xml(text).unwrap_err();
        let unclosed = "The element type \"b\" must be terminated by the matching end-tag \"</b>\".";
        assert_eq!(error("<a><b></a>"), unclosed);
        assert_eq!(error(""), "Premature end of file.");
        assert_eq!(error("text"), "Content is not allowed in prolog.");
        assert!(error("<a><b/>").starts_with("XML document structures"));
        assert!(error("<!DOCTYPE a><a/>").starts_with("DOCTYPE is disallowed"));
        assert!(error("<a>&x;</a>").starts_with("The entity \"x\""));
    }
}
