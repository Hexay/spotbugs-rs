//! Which generic classes have the type parameters of `Map`.

use crate::analysis::Classes;
use crate::java::is_identifier;

/// `isStraightGenericMap`; `name` is slashed.
pub fn has_parameters_of_map(name: &str, classes: &Classes) -> bool {
    if name == "java/util/Map" {
        return true;
    }
    let Ok(class) = classes.get(name) else { return false };
    class.source_signature().is_some_and(passes_parameters_to_map)
}

/// Matches `<K:L…;V:L…;>…Ljava/util/…Map<TK;TV;>;…`.
fn passes_parameters_to_map(signature: &str) -> bool {
    let Some(rest) = signature.strip_prefix('<') else { return true };
    let parameter = |rest: &str| {
        let (name, rest) = rest.split_once(":L")?;
        let (_, rest) = rest.split_once(';')?;
        is_identifier(name).then(|| (name.to_owned(), rest.to_owned()))
    };
    let Some((key, rest)) = parameter(rest) else { return false };
    let Some((value, rest)) = parameter(&rest) else { return false };
    let Some(supertypes) = rest.strip_prefix('>') else { return false };
    let wanted = format!("Map<T{key};T{value};>;");
    supertypes.match_indices(&wanted).any(|(end, _)| {
        let before = &supertypes[..end];
        before.match_indices("Ljava/util/").any(|(start, prefix)| {
            let between = &before[start + prefix.len()..];
            between.is_empty() || is_identifier(&between.replace('/', "_")) && !between.starts_with('/')
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_maps() {
        let map = "<K:Ljava/lang/Object;V:Ljava/lang/Object;>Ljava/util/AbstractMap<TK;TV;>;";
        assert!(passes_parameters_to_map(map));
        assert!(passes_parameters_to_map("Ljava/util/HashMap<Ljava/lang/String;TV;>;"));
        assert!(!passes_parameters_to_map(&map.replace("<TK;TV;>", "<TV;TK;>")));
        assert!(!passes_parameters_to_map("<V:Ljava/lang/Object;>Ljava/util/Map<TV;TV;>;"));
    }
}
