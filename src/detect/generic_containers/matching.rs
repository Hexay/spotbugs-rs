//! Whether a container can hold values of a type: `compareTypes` and `isGenericCollection`.

use crate::detect::context::Shared;
use crate::detect::equality::{Comparison, Compatibility};
use crate::types::{Category, Type, OBJECT};

const GENERIC_BASES: [&str; 7] = [
    "java/util/Map",
    "java/util/Collection",
    "java/lang/Iterable",
    "java/util/Iterator",
    "com/google/common/collect/Multimap",
    "com/google/common/collect/Multiset",
    "com/google/common/collect/Table",
];

/// `None` where the original throws, because something is not a reference type.
/// `is_all` if the types are containers of which only the parameters matter.
pub fn compare(
    shared: &Shared,
    expected: &Type,
    actual: &Type,
    is_all: bool,
) -> Option<Compatibility> {
    let names = [expected, actual].map(Type::to_string);
    if names[0] == names[1] || names[0] == OBJECT {
        return Some(Compatibility::SeemsOk);
    }
    let comparison = Comparison { shared, is_identity: false };
    let actual_kind = actual.category();
    Some(match (expected.category()?, actual_kind?) {
        (Category::Variable, _) if names[1] == OBJECT => Compatibility::SeemsOk,
        (Category::Wildcard, _) => Compatibility::SeemsOk,
        (Category::Parameterized, Category::Parameterized) if is_all => {
            return compare_parameters(shared, expected, actual);
        }
        _ if is_all => Compatibility::SeemsOk,
        (Category::Array, _) if actual.java_equals(&Type::object()) => {
            Compatibility::ArrayAndObject
        }
        (Category::Plain, Category::Plain) => comparison.of(expected, actual),
        (Category::Parameterized, Category::Plain) => with_plain(&comparison, expected, actual),
        (Category::Plain, Category::Parameterized) => with_plain(&comparison, actual, expected),
        (Category::Bounded(bound), _) => return compare(shared, bound, actual, is_all),
        (Category::Variable, _) | (_, Category::Variable) => Compatibility::SeemsOk,
        (Category::Array, Category::Array) => {
            let (Type::Array(a, m), Type::Array(b, n)) = (expected, actual) else { return None };
            if m != n {
                return Some(Compatibility::ArrayAndNonArray);
            }
            return compare(shared, a, b, is_all);
        }
        (Category::Array, _) | (_, Category::Array) => Compatibility::ArrayAndNonArray,
        (Category::Parameterized, Category::Parameterized) => {
            match compare(shared, &without_parameters(expected), &without_parameters(actual), is_all)? {
                Compatibility::SeemsOk => return compare_parameters(shared, expected, actual),
                found => found,
            }
        }
        _ => Compatibility::SeemsOk,
    })
}

fn compare_parameters(shared: &Shared, expected: &Type, actual: &Type) -> Option<Compatibility> {
    let (expected, actual) = (expected.parameters()?, actual.parameters()?);
    if expected.len() != actual.len() {
        return Some(Compatibility::SeemsOk);
    }
    for (expected, actual) in expected.iter().zip(actual) {
        let found = compare(shared, expected, actual, false)?;
        if found != Compatibility::SeemsOk {
            return Some(found);
        }
    }
    Some(Compatibility::SeemsOk)
}

fn without_parameters(kind: &Type) -> Type {
    kind.class_name().map_or_else(|| kind.clone(), |name| Type::Object(name.clone()))
}

/// `getPriorityForAssumingCompatible(GenericObjectType, Type)`
fn with_plain(comparison: &Comparison, generic: &Type, plain: &Type) -> Compatibility {
    let found = comparison.of(&without_parameters(generic), plain);
    let mut parameters = generic.parameters().unwrap_or_default().iter();
    if found.priority() == crate::bugs::NORMAL_PRIORITY
        && parameters.any(|parameter| plain.java_equals(parameter))
    {
        return Compatibility::MatchesTypeParameter;
    }
    found
}

/// Whether the type parameter of a class is that of its elements. `name` is slashed.
pub fn is_generic_collection(shared: &Shared, name: &str) -> bool {
    if GENERIC_BASES.contains(&name) {
        return true;
    }
    if !GENERIC_BASES.iter().any(|base| shared.classes.is_subtype(name, base)) {
        return false;
    }
    if name.starts_with("java/util/") || name.starts_with("com/google/common/collect/") {
        return true;
    }
    let Ok(class) = shared.classes.get(name) else { return false };
    let Some(signature) = class.source_signature() else { return false };
    let parameter = signature.strip_prefix('<').and_then(|rest| rest.split_once(':'));
    supertypes(signature).into_iter().any(|supertype| {
        let Some((base, arguments)) = supertype.split_once('<') else { return false };
        let passes_parameter = parameter.is_none_or(|(parameter, _)| {
            arguments.strip_prefix('T').is_some_and(|rest| rest.starts_with(parameter))
        });
        passes_parameter && is_generic_collection(shared, base.trim_start_matches('L'))
    })
}

/// `GenericUtilities.split` without the type parameters that a class declares.
fn supertypes(signature: &str) -> Vec<&str> {
    let mut skips_parameters = signature.starts_with('<');
    let mut all = Vec::new();
    let (mut depth, mut start) = (0, 0);
    for (i, c) in signature.char_indices() {
        match c {
            '<' => depth += 1,
            '>' => {
                depth -= 1;
                if depth == 0 && skips_parameters {
                    skips_parameters = false;
                    start = i + 1;
                }
            }
            ';' if depth == 0 => {
                all.push(&signature[start..=i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_supertypes() {
        let signature = "<T:Ljava/lang/Object;>La/B<TT;>;Lc/D<La/E<TT;>;>;";
        assert_eq!(supertypes(signature), ["La/B<TT;>;", "Lc/D<La/E<TT;>;>;"]);
        assert_eq!(supertypes("Lx/Y;"), ["Lx/Y;"]);
    }
}
