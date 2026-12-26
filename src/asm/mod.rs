//! Port of the parts of ASM's `ClassReader` 9.11 that `ClassParserUsingASM` makes use of.
//! It reads in the same order, to fail at the same place and to mention classes in the same order.

mod annotations;
mod class;
mod code;
mod constants;
mod failure;
mod instructions;
mod reader;
mod type_annotations;
mod unvisited;

use crate::java::JavaException;
use failure::Read;
use reader::ClassReader;

/// Hears about the class descriptors that the parsers create.
pub trait References {
    fn class(&mut self, name: &str);
    /// Of an annotation or an enum.
    fn signature(&mut self, signature: &str);
    /// It may be an array.
    fn class_constant(&mut self, name: &str);
    /// All that a signature contains.
    fn classes_in(&mut self, signature: &str);
}

pub struct Ignored;

impl References for Ignored {
    fn class(&mut self, _: &str) {}
    fn signature(&mut self, _: &str) {}
    fn class_constant(&mut self, _: &str) {}
    fn classes_in(&mut self, _: &str) {}
}

/// What `XClass` knows about its relatives.
#[derive(Debug, Default)]
pub struct Relatives {
    pub name: String,
    pub superclass: Option<String>,
    pub interfaces: Vec<String>,
    /// `getImmediateEnclosingClass`
    pub enclosing: Option<String>,
    pub source_file: Option<String>,
}

const PARSER: &str = "edu.umd.cs.findbugs.classfile.engine.ClassParserUsingASM";

/// Down to `ClassInfoAnalysisEngine.analyze`.
const READER_CALLERS: [&str; 6] = [
    "org.objectweb.asm.ClassReader.<init>(ClassReader.java:180)",
    "org.objectweb.asm.ClassReader.<init>(ClassReader.java:166)",
    "edu.umd.cs.findbugs.asm.FBClassReader.<init>(FBClassReader.java:35)",
    "edu.umd.cs.findbugs.classfile.engine.asm.ClassReaderAnalysisEngine.analyze(ClassReaderAnalysisEngine.java:48)",
    "edu.umd.cs.findbugs.classfile.engine.asm.ClassReaderAnalysisEngine.analyze(ClassReaderAnalysisEngine.java:34)",
    "edu.umd.cs.findbugs.classfile.impl.AnalysisCache.getClassAnalysis(AnalysisCache.java:265)",
];

const ANALYZE_WITH_READER: &str = "edu.umd.cs.findbugs.classfile.engine.ClassInfoAnalysisEngine.analyze(ClassInfoAnalysisEngine.java:75)";
const ANALYZE_WITH_PARSER: &str = "edu.umd.cs.findbugs.classfile.engine.ClassInfoAnalysisEngine.analyze(ClassInfoAnalysisEngine.java:79)";

/// For a file without content.
const EMPTY_FILE_FRAMES: [&str; 5] = [
    "edu.umd.cs.findbugs.io.IO.readAll(IO.java:95)",
    "edu.umd.cs.findbugs.classfile.engine.ClassDataAnalysisEngine.analyze(ClassDataAnalysisEngine.java:73)",
    "edu.umd.cs.findbugs.classfile.engine.ClassDataAnalysisEngine.analyze(ClassDataAnalysisEngine.java:42)",
    "edu.umd.cs.findbugs.classfile.impl.AnalysisCache.getClassAnalysis(AnalysisCache.java:265)",
    "edu.umd.cs.findbugs.classfile.engine.ClassInfoAnalysisEngine.analyze(ClassInfoAnalysisEngine.java:61)",
];

/// The exceptions have the frames down to `ClassInfoAnalysisEngine.analyze`.
pub fn read_class(data: &[u8], found: &mut dyn References) -> Result<Relatives, JavaException> {
    if data.is_empty() {
        return Err(failure::illegal_argument("").called_by(&EMPTY_FILE_FRAMES));
    }
    let reader = ClassReader::new(data)
        .map_err(|e| e.called_by(&READER_CALLERS).called_by(&[ANALYZE_WITH_READER]))?;
    parse(&reader, found).map_err(|e| {
        let caller = format!("{PARSER}.parse(ClassParserUsingASM.java:743)");
        e.called_by(&[&caller, ANALYZE_WITH_PARSER])
    })
}

/// `ClassParserUsingASM.parse`
fn parse(reader: &ClassReader, found: &mut dyn References) -> Read<Relatives> {
    let frame = |line| format!("{PARSER}.parse(ClassParserUsingASM.java:{line})");
    let relatives = class::accept(reader, found).map_err(|e| {
        let e = e.called_by(&[
            "edu.umd.cs.findbugs.asm.FBClassReader.accept(FBClassReader.java:44)",
            "org.objectweb.asm.ClassReader.accept(ClassReader.java:431)",
            &frame(557),
        ]);
        Box::new(e)
    })?;
    for item in reader.class_constants() {
        let name = reader.utf8(item).map_err(|e| Box::new(e.called_by(&[&frame(711)])))?;
        let name = name.ok_or_else(|| failure::null_pointer(&[&frame(712)]))?;
        found.class_constant(&name);
    }
    Ok(relatives)
}

#[cfg(test)]
mod tests {
    use super::{read_class, Ignored};

    #[test]
    fn explains_what_asm_cannot_read() {
        let text = |data: &[u8]| read_class(data, &mut Ignored).unwrap_err().text;
        assert!(text(b"just text").ends_with("Unsupported class file version 25976.8308"));
        let cut = [0xCA, 0xFE, 0xBA, 0xBE, 0, 0, 0, 52, 0, 2, 1, 0, 9];
        assert!(text(&[&cut[..], &[0; 9], &[1]].concat()).ends_with("out of bounds for length 23"));
        assert!(text(&cut[..7]).ends_with("Index 7 out of bounds for length 7"));
    }
}
