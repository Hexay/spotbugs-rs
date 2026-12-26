//! Port of `visitclass/PrintClass`: `printClass`.

use std::borrow::Cow;
use std::path::Path;

use super::class_text::{read_constants, ClassText};
use super::{missing, Run};
use crate::classpath::{JImage, Jar};
use crate::cli::Stop;
use crate::installation;
use crate::java::{compare_strings, no_first_character, JavaException, LINE_END};

const PRINT_CLASS: &str =
    "edu.umd.cs.findbugs.visitclass.PrintClass.printClass(PrintClass.java:146)";

fn main_frame(line: u32) -> String {
    format!("edu.umd.cs.findbugs.visitclass.PrintClass.main(PrintClass.java:{line})")
}

#[derive(Default)]
struct Options<'a> {
    has_constants: bool,
    has_code: bool,
    only_superclasses: bool,
    zip: Option<&'a str>,
    files: Vec<&'a str>,
}

pub fn main(run: &Run, args: &[String]) -> Result<i32, Stop> {
    let options = parse(args)?;
    if let Some(zip) = options.zip {
        print_archive(run, &options, zip)?;
        return Ok(0);
    }
    if options.files.is_empty() {
        eprint!("list: No input files specified{LINE_END}");
    }
    for file in options.files.iter().filter(|file| file.ends_with(".class")) {
        let data = std::fs::read(file).or_else(|error| {
            let parse = "org.apache.bcel.classfile.ClassParser.parse(ClassParser.java:137)";
            let exception = missing::of_stream(file, &error)?.called_by(&[parse]);
            Err(Stop::Uncaught(exception.called_by(&[PRINT_CLASS, &main_frame(137)])))
        })?;
        print_class(run, &options, &data, file, 137)?;
    }
    Ok(0)
}

/// Unknown options are ignored.
fn parse(args: &[String]) -> Result<Options<'_>, Stop> {
    let count = args.len();
    let mut options = Options::default();
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "" => {
                let exception = no_first_character().called_by(&[&main_frame(85)]);
                return Err(Stop::Uncaught(exception));
            }
            "-constants" => options.has_constants = true,
            "-code" => options.has_code = true,
            "-super" => options.only_superclasses = true,
            "-zip" => {
                let zip = args.next();
                options.zip = Some(zip.ok_or_else(|| {
                    let class = "java.lang.ArrayIndexOutOfBoundsException";
                    let message = format!("Index {count} out of bounds for length {count}");
                    Stop::Uncaught(JavaException::new(class, &message, &[&main_frame(93)]))
                })?);
            }
            arg if arg.starts_with('-') => {}
            arg if arg.ends_with(".zip") || arg.ends_with(".jar") => options.zip = Some(arg),
            arg => options.files.push(arg),
        }
    }
    options.has_code |= !options.has_constants;
    Ok(options)
}

fn print_archive(run: &Run, options: &Options, zip: &str) -> Result<(), Stop> {
    let unreadable = |error| Stop::Unsupported(format!("cannot read {zip}: {error}"));
    let mut jar = Jar::open(Path::new(zip)).or_else(|error| {
        Err(Stop::Uncaught(missing::of_zip(zip, &error)?.called_by(&[&main_frame(111)])))
    })?;
    let mut names = jar.entry_names();
    names.sort_by(|a, b| {
        let package = |name: &str| name.rfind('/').map_or("-".to_owned(), |end| name[..end].to_owned());
        compare_strings(&package(a), &package(b)).then_with(|| compare_strings(a, b))
    });
    let wanted: Vec<String> = options.files.iter().map(|file| file.replace('.', "/")).collect();
    for name in names.iter().filter(|name| name.ends_with(".class")) {
        if wanted.is_empty() || wanted.iter().any(|wanted| name.contains(wanted)) {
            let data = jar.read(name).map_err(unreadable)?.unwrap_or_default();
            print_class(run, options, &data, name, 130)?;
        }
    }
    Ok(())
}

/// `line` is where `main` calls this.
fn print_class(run: &Run, options: &Options, data: &[u8], file: &str, line: u32) -> Result<(), Stop> {
    crate::bcel::check(data, file).map_err(|failure| {
        Stop::Uncaught(failure.exception.called_by(&[PRINT_CLASS, &main_frame(line)]))
    })?;
    if options.only_superclasses {
        return print_superclasses(run, data);
    }
    let unsupported = |error| Stop::Unsupported(format!("cannot print {file}: {error}"));
    let (pool, end) = read_constants(data).map_err(unsupported)?;
    let class = ClassText::read(data, &data[end..], &pool).map_err(unsupported)?;
    let mut out = class.text(file).map_err(unsupported)? + LINE_END;
    if options.has_constants {
        out += &class.constants();
        out += LINE_END;
    }
    if options.has_code {
        for text in class.method_texts().map_err(unsupported)? {
            out += &text;
            out += LINE_END;
        }
    }
    print!("{out}");
    Ok(())
}

/// A class of SpotBugs itself or of its libraries. Without its jars, nothing is found.
fn class_of_spotbugs(name: &str) -> Option<Vec<u8>> {
    let entry = format!("{name}.class");
    installation::jars().iter().find_map(|jar| Jar::open(jar).ok()?.read(&entry).ok()?)
}

fn print_superclasses(run: &Run, data: &[u8]) -> Result<(), Stop> {
    let unreadable = |reason: String| Stop::Unsupported(format!("cannot find the superclasses: {reason}"));
    let image = JImage::open(&run.java_home.join("lib/modules"))
        .map_err(|error| unreadable(error.to_string()))?;
    let mut out = String::new();
    let mut data = Cow::Borrowed(data);
    loop {
        let class = crate::classfile::parse(&data).map_err(|error| unreadable(error.to_string()))?;
        out += &format!("{}  ", class.name.replace('/', "."));
        let Some(superclass) = class.superclass else { break };
        let found = image.class_bytes(&superclass).map_err(|error| unreadable(error.to_string()))?;
        let found = found.map(Cow::Borrowed);
        data = found.or_else(|| class_of_spotbugs(&superclass).map(Cow::Owned)).ok_or_else(|| {
            unreadable(format!("{superclass} is neither in the JDK nor in the jars of SpotBugs"))
        })?;
    }
    print!("{out}{LINE_END}");
    Ok(())
}
