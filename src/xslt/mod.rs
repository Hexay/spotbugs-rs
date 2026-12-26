//! A small XSLT processor whose results look like those of Saxon-HE 12.10. It knows what the
//! stylesheets of SpotBugs need and refuses others.

mod eval;
mod expression;
mod format_number;
mod functions;
mod output;
mod stylesheet;
mod token;
mod transform;
mod tree;
mod value;
mod writer;
pub mod xpath;

use self::output::Serializer;
use self::stylesheet::Stylesheet;
pub use self::transform::SORT_ERROR;
use self::transform::Transformer;
use self::tree::Tree;

pub struct Failure {
    pub reason: String,
    /// The result up to there.
    pub written: String,
}

impl From<String> for Failure {
    fn from(reason: String) -> Self {
        Self { reason, written: String::new() }
    }
}

pub fn transform(stylesheet: &str, source: &str) -> Result<String, Failure> {
    let mut stylesheet = Stylesheet::parse(stylesheet)?;
    let mut serializer = Serializer::new(std::mem::take(&mut stylesheet.output));
    match Transformer::new(&stylesheet, Tree::parse(source)?)?.run(&mut serializer) {
        Ok(()) => Ok(serializer.finish()),
        Err(reason) => Err(Failure { reason, written: serializer.out }),
    }
}

#[cfg(test)]
mod tests {
    use super::transform;

    fn run(body: &str) -> Result<String, String> {
        let stylesheet = format!(
            "<xsl:stylesheet xmlns:xsl='http://www.w3.org/1999/XSL/Transform' version='2.0'>
             <xsl:output omit-xml-declaration='yes'/>
             <xsl:key name='k' match='/r/i' use='@n'/>{body}</xsl:stylesheet>"
        );
        transform(&stylesheet, "<r><i n='b' x='2'>t</i><i n='a'>u</i></r>")
            .map_err(|failure| failure.reason)
    }

    #[test]
    fn applies_templates_in_order() {
        let text = run("<xsl:template match='/'><o><xsl:apply-templates select='r/i'>
            <xsl:sort select='@n'/></xsl:apply-templates></o></xsl:template>
            <xsl:template match='i'><p q='{@n}{position()}'><xsl:value-of select='.'/></p></xsl:template>
            <xsl:template match='i[@x]'><s><xsl:attribute name='z'>1</xsl:attribute></s></xsl:template>");
        assert_eq!(text.unwrap(), "<o><p q=\"a1\">u</p><s z=\"1\"/></o>");
    }

    #[test]
    fn refuses_what_it_does_not_know() {
        assert!(run("<xsl:template match='/'><xsl:number/></xsl:template>").is_err());
        assert!(run("<xsl:template match='/'><xsl:value-of select='doc(1)'/></xsl:template>").is_err());
    }

    #[test]
    fn evaluates_paths_keys_and_sequences() {
        let text = run("<xsl:template match='/'><o a='{count(//i[@n=$v])}'
            b=\"{key('k', 'a')}\" c='{(r/i/@x, 0)[1] + 1}' d='{if (r/j) then 1 else 2}'/>
            </xsl:template><xsl:variable name='v'>b</xsl:variable>");
        assert_eq!(text.unwrap(), "<o a=\"1\" b=\"u\" c=\"3\" d=\"2\"/>");
    }

    #[test]
    fn replaces_with_groups() {
        let text = run("<xsl:template match='/'><xsl:value-of
            select=\"replace(' x  y', '\\s+(.)', '$1-')\"/></xsl:template>");
        assert_eq!(text.unwrap(), "x-y-");
    }
}
