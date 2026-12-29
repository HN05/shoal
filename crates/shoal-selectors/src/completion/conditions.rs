use super::{Names, Word};
use crate::{Kind, Property, Query, Type};

/// A condition typed up to a word that completes: `text` is all before
/// that word.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Condition {
    kind: Kind,
    text: String,
    wants: Wants,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Wants {
    /// A state or a property, where a comparison or a state starts.
    Operand,
    /// Yes or no, after the operator of a property that is either.
    Bool,
    /// The unit of the digits before it, compared with a size.
    Unit,
}

/// Where the `[` of a condition that `word` leaves open stands.
pub(super) fn unclosed(word: &str) -> Option<usize> {
    let mut open = None;
    let mut quoted = false;
    let mut chars = word.char_indices();
    while let Some((at, char)) = chars.next() {
        match char {
            '\\' if quoted => {
                chars.next();
            }
            '"' if open.is_some() => quoted = !quoted,
            _ if quoted => {}
            '[' if open.is_none() && !names_entry(&word[..at]) => open = Some(at),
            ']' => open = None,
            _ => {}
        }
    }
    open
}

/// Whether `before` ends within the name of a section's entry, where a
/// `[` is part of the name.
fn names_entry(before: &str) -> bool {
    let owners = before.split('/').rev().skip(1);
    owners.into_iter().any(crate::paths::opens_entry)
}

impl Condition {
    /// The condition `word` leaves open at `open`, where something
    /// completes it.
    pub(super) fn of(word: &str, open: usize) -> Option<Self> {
        let narrowed = Query::parse(&word[..open]).ok()?;
        if let Query::Set(set) = &narrowed
            && !set.takes_condition()
        {
            return None;
        }
        let kind = narrowed.kind();
        let typed = &word[open + 1..];
        // An odd number of quotes leaves the last one's text open.
        let quotes = typed.replace("\\\\", "").replace("\\\"", "");
        if quotes.matches('"').count() % 2 == 1 {
            return None;
        }
        let in_word = |char: char| char.is_ascii_alphanumeric() || matches!(char, '/' | '_' | '.');
        let last = typed.trim_end_matches(in_word).len();
        let (before, last) = typed.split_at(last);
        let before = before.trim_end();
        let (wants, kept) = match before.trim_end_matches(['=', '<', '>', '!']) {
            compared if before.ends_with(['=', '<', '>']) => {
                let name = compared.trim_end();
                let name = &name[name.trim_end_matches(in_word).len()..];
                let property = Property::of(kind).iter().find(|held| held.path() == name)?;
                match property.value_type() {
                    Type::Bool => (Wants::Bool, 0),
                    Type::Bytes => {
                        let digits = last.trim_end_matches(|char: char| char.is_ascii_alphabetic());
                        (digits.parse::<f64>().is_ok()).then_some((Wants::Unit, digits.len()))?
                    }
                    Type::Text | Type::Number => return None,
                }
            }
            _ if before.is_empty() || before.ends_with(['&', '|', '!', '(']) => (Wants::Operand, 0),
            _ => return None,
        };
        let text = word[..word.len() - last.len() + kept].to_owned();
        Some(Self { kind, text, wants })
    }

    pub(super) fn words(&self) -> Vec<Word> {
        let word = |text: String, names| Word {
            text: format!("{}{text}", self.text),
            names,
        };
        match self.wants {
            Wants::Operand => {
                let states = (self.kind.filters().iter())
                    .map(|filter| word(filter.to_string(), Names::Filter(*filter)));
                let properties = (Property::of(self.kind).iter())
                    .map(|property| word(property.path(), Names::Property(*property)));
                states.chain(properties).collect()
            }
            Wants::Bool => ["true", "false"]
                .map(|value| word(value.to_owned(), Names::Literal))
                .into(),
            Wants::Unit => (Type::Bytes.units().into_iter())
                .map(|unit| word(unit.to_owned(), Names::Literal))
                .collect(),
        }
    }
}
