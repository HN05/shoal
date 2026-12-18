use std::fmt;

use crate::{Kind, Section};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    Malformed(String),
    TooLarge(String),
    Prefix {
        text: String,
        letters: String,
    },
    Spelling {
        text: String,
        right: String,
    },
    NoKind {
        text: String,
        number: u64,
        kinds: Vec<Kind>,
    },
    Owner {
        text: String,
        kind: Kind,
        owner: Option<Kind>,
    },
    /// An entity after a step: a chain starts at one entity.
    Chain(String),
    /// `//` or `..` on a kind without a hierarchy.
    Hierarchy {
        text: String,
        kind: Kind,
    },
    /// A post or review after no entity of the kinds it follows.
    Within {
        text: String,
        kind: Kind,
    },
    Step {
        text: String,
        from: Kind,
        to: Kind,
    },
    Filter {
        text: String,
        kind: Kind,
        name: String,
    },
    FilteredOne(String),
    SetKind {
        text: String,
        given: Kind,
        kinds: Vec<Kind>,
    },
    NoCurrent {
        text: String,
        kind: Kind,
    },
    CurrentKind {
        text: String,
        kinds: Vec<Kind>,
    },
    Kind {
        text: String,
        given: Kind,
        number: u64,
        kinds: Vec<Kind>,
    },
    /// A section the kind does not hold, or for no kind, a word that
    /// names no section.
    Section {
        text: String,
        kind: Option<Kind>,
        word: String,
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
            Self::Section { text, kind, word } => {
                let sections = |sections: &[Section]| {
                    let words: Vec<String> = sections
                        .iter()
                        .map(|section| section.word().to_owned())
                        .collect();
                    alternatives(&words)
                };
                match kind.map(|kind| (kind, Section::of(kind))) {
                    None => write!(
                        f,
                        "`{text}`: `{word}` is no section; a section is {}",
                        sections(&Section::ALL)
                    ),
                    Some((kind, [])) => {
                        write!(
                            f,
                            "`{text}`: {} {kind} holds no sections",
                            article(kind.noun())
                        )
                    }
                    Some((kind, held)) => write!(
                        f,
                        "`{text}`: {} {kind} holds no section `{word}`; it holds {}",
                        article(kind.noun()),
                        sections(held)
                    ),
                }
            }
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
            Self::Within { text, kind } => {
                let kinds: Vec<String> = (kind.within().iter())
                    .map(|within| within.noun().to_owned())
                    .collect();
                let examples: Vec<String> = (kind.within().iter())
                    .map(|within| format!("{}1/{}2", within.prefix(), kind.prefix()))
                    .collect();
                write!(
                    f,
                    "`{text}`: {} {kind} follows its {}, as in {}",
                    article(kind.noun()),
                    alternatives(&kinds),
                    alternatives(&examples)
                )
            }
            Self::Chain(text) => write!(
                f,
                "`{text}` names an entity where only a step to a set may follow: name one entity, at most after its owner, such as r12/ci2765, then steps to sets, such as m1/s/pr"
            ),
            Self::Hierarchy { text, kind } => write!(
                f,
                "`{text}`: {} {} has no hierarchy for `//` or `..` to follow; spaces, issues and PRs do",
                article(kind.noun()),
                kind.noun()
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
            Self::NoCurrent { text, kind } => write!(
                f,
                "`{text}`: there is no current {kind}; name one by its number, such as {}1",
                kind.prefix()
            ),
            Self::CurrentKind { text, kinds } => write!(
                f,
                "`{text}` names no {} here: say {}",
                alternatives(
                    &kinds
                        .iter()
                        .map(|kind| kind.noun().to_owned())
                        .collect::<Vec<_>>()
                ),
                current_forms(kinds)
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

fn nouns(kinds: &[Kind]) -> String {
    let nouns: Vec<String> = (kinds.iter())
        .map(|kind| format!("{} {kind}", article(kind.noun())))
        .collect();
    alternatives(&nouns)
}

fn forms(kinds: &[Kind], number: u64) -> String {
    let forms: Vec<String> = (kinds.iter())
        .map(|kind| format!("{}{number}", kind.prefix()))
        .collect();
    alternatives(&forms)
}

fn current_forms(kinds: &[Kind]) -> String {
    let forms: Vec<String> = (kinds.iter())
        .map(|kind| match crate::Current::of_kind(*kind) {
            Some(current) => current.to_string(),
            None => format!("{}1", kind.prefix()),
        })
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

fn alternatives(items: &[String]) -> String {
    match items {
        [] => String::new(),
        [only] => only.clone(),
        [rest @ .., last] => format!("{} or {last}", rest.join(", ")),
    }
}

#[cfg(test)]
mod tests;
