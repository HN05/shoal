//! The `name` and `description` a `SKILL.md` states in its YAML
//! frontmatter, which agents need to load the skill, and writing those it
//! lacks.

/// The fields of a frontmatter that Shoal reads; `None` for one that is
/// missing or empty.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Fields {
    pub(crate) name: Option<String>,
    pub(crate) description: Option<String>,
}

const FENCE: &str = "---";

/// The frontmatter's lines, between its fences, and the text after it;
/// `None` when `text` opens with none.
fn split(text: &str) -> Option<(Vec<&str>, &str)> {
    let mut lines = text.split_inclusive('\n');
    if lines.next()?.trim_end() != FENCE {
        return None;
    }
    let mut inside = Vec::new();
    let mut consumed = text.find('\n')? + 1;
    for line in lines {
        consumed += line.len();
        if line.trim_end() == FENCE {
            return Some((inside, &text[consumed..]));
        }
        inside.push(line.trim_end_matches(['\n', '\r']));
    }
    None
}

pub(crate) fn fields(text: &str) -> Fields {
    let Some((lines, _)) = split(text) else {
        return Fields::default();
    };
    Fields {
        name: value(&lines, "name"),
        description: value(&lines, "description"),
    }
}

/// The value of the top-level `key`: a plain or quoted scalar on its line,
/// or a block scalar's indented lines.
fn value(lines: &[&str], key: &str) -> Option<String> {
    let at = lines.iter().position(|line| {
        line.strip_prefix(key)
            .is_some_and(|rest| rest.trim_start().starts_with(':'))
    })?;
    let inline = lines[at][key.len()..].trim_start()[1..].trim();
    let value = if inline.is_empty() || inline.starts_with(['|', '>']) {
        let block: Vec<&str> = (lines[at + 1..].iter())
            .take_while(|line| line.is_empty() || line.starts_with([' ', '\t']))
            .map(|line| line.trim())
            .filter(|line| !line.is_empty())
            .collect();
        block.join(" ")
    } else {
        unquoted(without_comment(inline))
    };
    (!value.is_empty()).then_some(value)
}

/// A scalar without the comment after it: a quoted one up to its closing
/// quote, which may hold a `#`, and a plain one up to ` #`.
fn without_comment(value: &str) -> &str {
    if let Some(end) = closing_quote(value) {
        return &value[..=end];
    }
    if value.starts_with('#') {
        return "";
    }
    let comment =
        (value.char_indices()).find(|&(at, c)| c == '#' && value[..at].ends_with([' ', '\t']));
    comment.map_or(value, |(at, _)| value[..at].trim_end())
}

/// Where the quote that opens `value` closes: a `"` no `\\` escapes, or a
/// `'` that no second `'` doubles; `None` for a plain scalar.
fn closing_quote(value: &str) -> Option<usize> {
    let quote = value.chars().next().filter(|c| matches!(c, '"' | '\''))?;
    let bytes = value.as_bytes();
    let mut at = 1;
    while at < bytes.len() {
        match (quote, bytes[at]) {
            ('"', b'\\') => at += 1,
            ('\'', b'\'') if bytes.get(at + 1) == Some(&b'\'') => at += 1,
            (_, byte) if byte == quote as u8 => return Some(at),
            _ => {}
        }
        at += 1;
    }
    None
}

fn unquoted(value: &str) -> String {
    if let Some(inner) = (value.strip_prefix('\'')).and_then(|rest| rest.strip_suffix('\'')) {
        return inner.replace("''", "'");
    }
    let Some(inner) = (value.strip_prefix('"')).and_then(|rest| rest.strip_suffix('"')) else {
        return value.to_owned();
    };
    let mut unescaped = String::new();
    let mut characters = inner.chars();
    while let Some(character) = characters.next() {
        unescaped.push(match (character, characters.clone().next()) {
            ('\\', Some(escaped)) => {
                characters.next();
                match escaped {
                    'n' => '\n',
                    't' => '\t',
                    other => other,
                }
            }
            (character, _) => character,
        });
    }
    unescaped
}

/// `text` with `missing` written into its frontmatter, or into a new one
/// before it; the fields it has stay as they are.
pub(crate) fn with_fields(text: &str, missing: &Fields) -> String {
    let mut added = String::new();
    let mut keys = Vec::new();
    if let Some(name) = &missing.name {
        added.push_str(&format!("name: {name}\n"));
        keys.push("name");
    }
    if let Some(description) = &missing.description {
        added.push_str(&format!("description: {}\n", quoted(description)));
        keys.push("description");
    }
    if added.is_empty() {
        return text.to_owned();
    }
    match split(text) {
        Some((lines, rest)) => {
            let kept = without_keys(&lines, &keys);
            let kept: String = kept.iter().map(|line| format!("{line}\n")).collect();
            format!("{FENCE}\n{added}{kept}{FENCE}\n{rest}")
        }
        None => format!("{FENCE}\n{added}{FENCE}\n\n{text}"),
    }
}

/// `lines` without each top-level key of `keys` and the indented lines of
/// its value, such as an empty one that Shoal fills in.
fn without_keys<'a>(lines: &[&'a str], keys: &[&str]) -> Vec<&'a str> {
    let mut kept = Vec::new();
    let mut dropping = false;
    for line in lines {
        let continues = line.is_empty() || line.starts_with([' ', '\t']);
        if dropping && continues {
            continue;
        }
        dropping = keys.iter().any(|key| {
            line.strip_prefix(key)
                .is_some_and(|rest| rest.trim_start().starts_with(':'))
        });
        if !dropping {
            kept.push(*line);
        }
    }
    kept
}

/// `value` as a double-quoted YAML scalar, which any text can be.
fn quoted(value: &str) -> String {
    let mut quoted = String::from('"');
    for character in value.chars() {
        match character {
            '"' => quoted.push_str("\\\""),
            '\\' => quoted.push_str("\\\\"),
            '\n' => quoted.push_str("\\n"),
            '\t' => quoted.push_str("\\t"),
            character => quoted.push(character),
        }
    }
    quoted.push('"');
    quoted
}

#[cfg(test)]
mod tests;
