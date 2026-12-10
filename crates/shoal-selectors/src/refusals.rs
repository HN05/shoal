use std::fmt;

use crate::Kind;

/// Why text is not a selector a position takes. Each refusal names the
/// form that would be.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// Not a prefix and digits at all.
    Malformed(String),
    /// A number too large for its kind.
    TooLarge(String),
    /// Letters that are no kind's prefix.
    Prefix { text: String, letters: String },
    /// A kind spelt out, or in capitals, instead of by its prefix; `right`
    /// is the selector it meant.
    Spelling { text: String, right: String },
    /// A number without a prefix where it could name any of `kinds`, or,
    /// when `kinds` is empty, wherever a selector needs its prefix.
    NoKind {
        text: String,
        number: u64,
        kinds: Vec<Kind>,
    },
    /// An owner before `/` that does not number `kind`, which `owner` does,
    /// or none.
    Owner {
        text: String,
        kind: Kind,
        owner: Option<Kind>,
    },
    /// More than one `/`, a chain of steps.
    Chain(String),
    /// A set of `to` one step from an entity of `from`, where no step leads.
    Step { text: String, from: Kind, to: Kind },
    /// A filter `name` that sets of `kind` do not take.
    Filter {
        text: String,
        kind: Kind,
        name: String,
    },
    /// Filters after a selector of one entity, which only a set takes.
    FilteredOne(String),
    /// A set of `given` where only `kinds` fit.
    SetKind {
        text: String,
        given: Kind,
        kinds: Vec<Kind>,
    },
    /// A selector of `given` where only `kinds` fit.
    Kind {
        text: String,
        given: Kind,
        number: u64,
        kinds: Vec<Kind>,
    },
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Malformed(text) => write!(
                f,
                "`{text}` is not a selector: name an entity by its prefix and number, such as s12, pr42 or r12/ci2765"
            ),
            Self::TooLarge(text) => write!(f, "`{text}` names a number too large for its kind"),
            Self::Prefix { text, letters } => write!(
                f,
                "`{text}` starts with `{letters}`, which is no kind's prefix: use {}",
                every_prefix()
            ),
            Self::Spelling { text, right } => write!(f, "say `{right}`, not `{text}`"),
            Self::NoKind {
                text,
                number,
                kinds,
            } if kinds.is_empty() => write!(
                f,
                "`{text}` names no kind: give it a prefix, such as s{number} or pr{number}"
            ),
            Self::NoKind {
                text,
                number,
                kinds,
            } => write!(
                f,
                "`{text}` could name {}: say {}",
                nouns(kinds),
                forms(kinds, *number)
            ),
            Self::Owner {
                text,
                kind,
                owner: Some(owner),
            } => write!(
                f,
                "`{text}`: {} {kind} belongs to a {owner}, named before the `/`, such as {}1/{}2",
                article(kind.noun()),
                owner.prefix(),
                kind.prefix()
            ),
            Self::Owner {
                text,
                kind,
                owner: None,
            } => write!(
                f,
                "`{text}`: {} {kind} has no owner before a `/`; name it as {}1",
                article(kind.noun()),
                kind.prefix()
            ),
            Self::Chain(text) => write!(
                f,
                "`{text}` has more than one `/`: name one entity, at most after its owner, such as r12/ci2765, or one step to a set, such as m1/s"
            ),
            Self::Step { text, from, to } => match from.steps().as_slice() {
                [] => write!(
                    f,
                    "`{text}`: no step leads from {} {from}",
                    article(from.noun())
                ),
                steps => write!(
                    f,
                    "`{text}`: no step leads from {} {from} to its {}s; from {} {from} a step reaches {}",
                    article(from.noun()),
                    to.noun(),
                    article(from.noun()),
                    alternatives(
                        &steps
                            .iter()
                            .map(|kind| format!("/{}", kind.prefix()))
                            .collect::<Vec<_>>()
                    )
                ),
            },
            Self::Filter { text, kind, name } => match kind.filters() {
                [] => write!(f, "`{text}`: a set of {}s takes no filter", kind.noun()),
                filters => write!(
                    f,
                    "`{text}`: a set of {}s takes no filter `{name}`; it takes {}",
                    kind.noun(),
                    alternatives(
                        &filters
                            .iter()
                            .map(|filter| format!(":{filter}"))
                            .collect::<Vec<_>>()
                    )
                ),
            },
            Self::SetKind { text, given, kinds } => write!(
                f,
                "`{text}` names {}s, where {} belongs",
                given.noun(),
                nouns(kinds)
            ),
            Self::FilteredOne(text) => write!(
                f,
                "`{text}` names one entity, which takes no filter: filter a set, such as r12/pr:open"
            ),
            Self::Kind {
                text,
                given,
                number,
                kinds,
            } => write!(
                f,
                "`{text}` names {} {given}, where {} belongs: say {}",
                article(given.noun()),
                nouns(kinds),
                forms(kinds, *number)
            ),
        }
    }
}

impl std::error::Error for Refusal {}

/// `kinds` as a phrase, such as `a space or an issue`.
fn nouns(kinds: &[Kind]) -> String {
    let nouns: Vec<String> = (kinds.iter())
        .map(|kind| format!("{} {kind}", article(kind.noun())))
        .collect();
    alternatives(&nouns)
}

/// The selector of each of `kinds` numbered `number`, such as `s12 or i12`.
fn forms(kinds: &[Kind], number: u64) -> String {
    let forms: Vec<String> = (kinds.iter())
        .map(|kind| format!("{}{number}", kind.prefix()))
        .collect();
    alternatives(&forms)
}

fn every_prefix() -> String {
    let prefixes: Vec<String> = (Kind::ALL.iter())
        .map(|kind| format!("{} for {} {kind}", kind.prefix(), article(kind.noun())))
        .collect();
    prefixes.join(", ")
}

fn article(noun: &str) -> &'static str {
    match noun.starts_with(['a', 'e', 'i', 'o', 'u']) {
        true => "an",
        false => "a",
    }
}

/// `items` joined as `a, b or c`.
fn alternatives(items: &[String]) -> String {
    match items {
        [] => String::new(),
        [only] => only.clone(),
        [rest @ .., last] => format!("{} or {last}", rest.join(", ")),
    }
}

#[cfg(test)]
mod tests;
