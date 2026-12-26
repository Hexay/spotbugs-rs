//! Methods of the JDK that the interpreter does itself: native ones, and some that need more of the
//! JDK than it can run.

use std::rc::Rc;

use super::boxes::{string, units};
use super::classes::{array_of, Class, Method};
use super::stop::{Run, Stop};
use super::value::{Payload, Value};
use super::{formats, mirrors, searching, Machine};
use crate::classfile::Member;
use crate::java::character::{to_lower_case, to_upper_case};
use crate::java::{double_to_string, float_to_string, language, LINE_END};

pub(super) type Native = fn(&mut Machine, &[Value]) -> Run<Option<Value>>;

/// Packages of the JDK whose classes run like in a real JVM, without those of the lists below.
const PACKAGES: [&str; 6] = [
    "java/lang/", "java/util/", "java/util/regex/", "java/util/function/", "jdk/internal/math/",
    "jdk/internal/util/",
];

// TODO: support these, and `java/util/stream`, `java/util/concurrent`, `java/text`, `java/time` and
// `java/net`. A validator that needs them runs in the original.
const UNSUPPORTED: [&str; 23] = [
    "java/lang/Class", "java/lang/ClassLoader", "java/lang/ClassValue", "java/lang/Module",
    "java/lang/Package", "java/lang/Process", "java/lang/ProcessBuilder", "java/lang/Runtime",
    "java/lang/SecurityManager", "java/lang/StackWalker", "java/lang/System", "java/lang/Thread",
    "java/lang/ThreadGroup", "java/util/Calendar", "java/util/Currency",
    "java/util/Date", "java/util/Formatter", "java/util/Locale", "java/util/Random",
    "java/util/ResourceBundle", "java/util/ServiceLoader", "java/util/TimeZone", "java/util/UUID",
];

pub(super) fn is_supported(class: &str) -> bool {
    let package = &class[..class.rfind('/').map_or(0, |slash| slash + 1)];
    let outer = class.split('$').next().unwrap_or(class);
    PACKAGES.contains(&package) && !UNSUPPORTED.contains(&outer)
}

pub(super) fn has(method: &Method) -> bool {
    find(&method.class.name, method.member()).is_some()
}

pub(super) fn find(class: &str, member: &Member) -> Option<Native> {
    if !class.starts_with("java/") && !class.starts_with("jdk/") {
        return None;
    }
    let native: Native = match (class, member.name.as_str()) {
        (_, "registerNatives") => |_, _| Ok(None),
        ("java/lang/Object", "getClass") => |machine, args| {
            let class = args[0].object()?.class.clone();
            machine.mirror(&class).map(Some)
        },
        ("java/lang/Object", "hashCode") => |_, args| int(args[0].object()?.hash),
        ("java/lang/System", "identityHashCode") => |_, args| {
            int(args[0].reference()?.map_or(0, |object| object.hash))
        },
        ("java/lang/Object", "clone") => |machine, args| {
            let copy = machine.copy(args[0].object()?)?;
            Ok(Some(Value::Ref(copy)))
        },
        ("java/lang/Throwable", "fillInStackTrace") if member.descriptor.starts_with("(I)") => {
            |machine, args| {
                let exception = args[0].object()?;
                if let Payload::Trace(trace) = &exception.payload {
                    trace.replace(machine.trace(exception));
                }
                Ok(Some(args[0].clone()))
            }
        }
        ("java/lang/System", "arraycopy") => |machine, args| copy_elements(machine, args),
        ("java/lang/System", "lineSeparator") => |machine, _| machine.literal(LINE_END).map(Some),
        ("java/lang/System", "getSecurityManager") => |_, _| Ok(Some(Value::Null)),
        // Only salts the order of immutable collections, which is random in the original.
        ("java/lang/System", "nanoTime") => |_, _| Ok(Some(Value::Long(0))),
        ("jdk/internal/misc/VM", "getSavedProperty") => |_, _| Ok(Some(Value::Null)),
        ("jdk/internal/misc/VM", "initializeFromArchive") => |_, _| Ok(None),
        ("java/lang/StringUTF16", "isBigEndian") => |_, _| Ok(Some(Value::boolean(false))),
        ("java/lang/String", "intern") => |machine, args| {
            let units = units(args[0].object()?)?;
            machine.interned(units).map(Some)
        },
        ("java/lang/String", "format") if member.descriptor.starts_with("(Ljava/lang/String;") => {
            formats::format
        }
        ("java/lang/String", "toLowerCase") => {
            |machine, args| change_case(machine, args, to_lower_case)
        }
        ("java/lang/String", "toUpperCase") => {
            |machine, args| change_case(machine, args, to_upper_case)
        }
        // `FloatingDecimal` makes some, but the interpreter gets on without them.
        ("java/lang/ThreadLocal", "<clinit>") => |_, _| Ok(None),
        ("java/lang/ThreadLocal", "nextHashCode") => |_, _| int(0),
        // Reads a system property that nobody sets.
        ("java/util/Arrays$LegacyMergeSort", "<clinit>") => |_, _| Ok(None),
        ("java/lang/Float", "floatToRawIntBits") => {
            |_, args| int(args[0].float()?.to_bits() as i32)
        }
        ("java/lang/Float", "intBitsToFloat") => {
            |_, args| Ok(Some(Value::Float(f32::from_bits(args[0].int()? as u32))))
        }
        ("java/lang/Double", "doubleToRawLongBits") => {
            |_, args| Ok(Some(Value::Long(args[0].double()?.to_bits() as i64)))
        }
        ("java/lang/Double", "longBitsToDouble") => {
            |_, args| Ok(Some(Value::Double(f64::from_bits(args[0].long()? as u64))))
        }
        ("jdk/internal/math/FloatingDecimal", "toJavaFormatString") => |machine, args| {
            let text = machine.new_text(&number_text(&args[0])?)?;
            Ok(Some(Value::Ref(text)))
        },
        ("jdk/internal/math/FloatingDecimal", "appendTo") => |machine, args| {
            let text = Value::Ref(machine.new_text(&number_text(&args[0])?)?);
            let class = "java/lang/AbstractStringBuilder";
            let descriptor = "(Ljava/lang/String;)Ljava/lang/AbstractStringBuilder;";
            machine.call_method(class, "append", descriptor, vec![args[1].clone(), text])?;
            Ok(None)
        },
        ("java/lang/StrictMath", "sqrt") => {
            |_, args| Ok(Some(Value::Double(args[0].double()?.sqrt())))
        }
        ("java/lang/reflect/Array", "newInstance") if member.descriptor.contains("Class;I)") => {
            |machine, args| {
                let class = array_of_mirror(&mirrors::name(&args[0])?);
                machine.empty_array(&class, args[1].int()?).map(Some)
            }
        }
        ("java/lang/Class", name) => return mirrors::find(name, &member.descriptor),
        ("java/util/regex/Pattern" | "java/util/regex/Matcher", name) => {
            return searching::find(name, &member.descriptor);
        }
        _ => return None,
    };
    Some(native)
}

pub(super) fn int(value: i32) -> Run<Option<Value>> {
    Ok(Some(Value::Int(value)))
}

fn number_text(number: &Value) -> Run<String> {
    match number {
        Value::Float(value) => Ok(float_to_string(*value)),
        number => Ok(double_to_string(number.double()?)),
    }
}

/// The name of the class of arrays of a class or primitive type.
fn array_of_mirror(name: &str) -> String {
    let primitive = mirrors::PRIMITIVES.iter().find(|(_, primitive)| *primitive == name);
    primitive.map_or_else(|| array_of(name), |(descriptor, _)| format!("[{descriptor}"))
}

/// `String.toLowerCase` and `String.toUpperCase`
fn change_case(
    machine: &mut Machine,
    args: &[Value],
    change: fn(u32) -> u32,
) -> Run<Option<Value>> {
    let text = string(args[0].object()?)?;
    if let Some(locale) = args.get(1) {
        locale.object()?;
    }
    // TODO: letters that become several ones, and the sigma at the end of a word.
    let is_special = |ch: char| ch.to_uppercase().count() > 1 || matches!(ch, '\u{130}' | 'Σ');
    // Without a locale, the default one applies.
    let has_own_rules = args.len() == 1 && ["tr", "az", "lt"].contains(&language().as_str());
    if has_own_rules || text.contains(is_special) {
        return Err(Stop::unsupported("the case of unusual letters"));
    }
    let changed = text.chars().filter_map(|ch| char::from_u32(change(ch.into())));
    let changed: String = changed.collect();
    // The original returns the same object if nothing changes.
    if changed == text {
        return Ok(Some(args[0].clone()));
    }
    machine.new_text(&changed).map(|text| Some(Value::Ref(text)))
}

/// `System.arraycopy`
fn copy_elements(machine: &mut Machine, args: &[Value]) -> Run<Option<Value>> {
    let place = |at: usize| Ok::<_, Stop>(usize::try_from(args[at].int()?).ok());
    let (Some(source), Some(target)) = (args[0].reference()?, args[2].reference()?) else {
        return Err(Stop::unsupported("a copy from or to null"));
    };
    let (from, to, length) = (place(1)?, place(3)?, place(4)?);
    let wrong = || Stop::unsupported("a copy that fails");
    let (from, to) = (from.ok_or_else(wrong)?, to.ok_or_else(wrong)?);
    let length = length.ok_or_else(wrong)?;
    let moved = source.elements()?.borrow().get(from..from + length).map(<[Value]>::to_vec);
    let moved = moved.ok_or_else(wrong)?;
    if to + length > target.elements()?.borrow().len() {
        return Err(wrong());
    }
    if source.class.name == target.class.name {
        target.elements()?.borrow_mut()[to..to + length].clone_from_slice(&moved);
        return Ok(None);
    }
    if [&source.class, &target.class].iter().any(|class| has_primitives(class)) {
        return Err(wrong());
    }
    for (index, value) in moved.into_iter().enumerate() {
        machine.store_element(&args[2], (to + index) as i32, value)?;
    }
    Ok(None)
}

fn has_primitives(array: &Rc<Class>) -> bool {
    !array.name.starts_with("[L") && !array.name.starts_with("[[")
}
