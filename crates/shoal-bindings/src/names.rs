//! Spellings of the document's names in the generated languages.

/// `thread_kind` and `ThreadKind` from `ThreadKind`, `thread-kind` or
/// `thread_kind`: the words of a name.
fn words(name: &str) -> Vec<String> {
    let mut words: Vec<String> = Vec::new();
    let mut current = String::new();
    let mut previous: Option<char> = None;
    for character in name.chars() {
        if !character.is_ascii_alphanumeric() {
            if !current.is_empty() {
                words.push(std::mem::take(&mut current));
            }
            previous = None;
            continue;
        }
        let starts_word = character.is_ascii_uppercase()
            && previous
                .is_some_and(|previous| previous.is_ascii_lowercase() || previous.is_ascii_digit());
        if starts_word && !current.is_empty() {
            words.push(std::mem::take(&mut current));
        }
        current.push(character.to_ascii_lowercase());
        previous = Some(character);
    }
    if !current.is_empty() {
        words.push(current);
    }
    words
}

pub fn snake(name: &str) -> String {
    words(name).join("_")
}

pub fn upper_snake(name: &str) -> String {
    snake(name).to_ascii_uppercase()
}

/// The constant that names the enumeration value `value`: `PLUS_1` and
/// `MINUS_1` for `+1` and `-1`, else `value` in upper snake case.
pub fn constant(value: &str) -> String {
    let signed = match (value.strip_prefix('+'), value.strip_prefix('-')) {
        (Some(rest), _) => format!("plus_{rest}"),
        (None, Some(rest)) => format!("minus_{rest}"),
        (None, None) => value.to_owned(),
    };
    upper_snake(&signed)
}

pub fn pascal(name: &str) -> String {
    (words(name).iter())
        .map(|word| {
            let mut characters = word.chars();
            characters.next().map_or_else(String::new, |first| {
                first.to_ascii_uppercase().to_string() + characters.as_str()
            })
        })
        .collect()
}

/// `name` as an identifier of a language whose reserved words are
/// `keywords`: unchanged, or with a trailing underscore.
pub fn identifier(name: &str, keywords: &[&str]) -> String {
    let name = snake(name);
    if keywords.contains(&name.as_str()) {
        format!("{name}_")
    } else {
        name
    }
}

/// Whether `name` is a valid identifier in both Python and Lua, so a
/// constant or member can carry it.
pub fn is_identifier(name: &str) -> bool {
    let mut characters = name.chars();
    characters
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic() || first == '_')
        && characters.all(|character| character.is_ascii_alphanumeric() || character == '_')
}

#[cfg(test)]
mod tests;
