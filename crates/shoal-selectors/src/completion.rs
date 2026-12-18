use crate::{Filter, Kind, Query, Relation, Section, Selector};

/// What a position takes, as completion offers it: selectors of its kinds,
/// and where it takes them, sets and an entity's sections.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Accepts {
    pub kinds: &'static [Kind],
    /// Whether it takes a set, such as `pr` or `m1/s:-done`.
    pub sets: bool,
    /// Whether it takes one section of an entity, such as `s12/progress`.
    pub sections: bool,
    /// Whether it takes an item after its owner, such as `r12/pr42`, or
    /// only one of the space it acts in.
    pub owned: bool,
}

/// What the word typed so far at a selector position goes on with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Typing {
    /// A selector without an owner.
    Alone,
    /// What follows `owner/`: an item the owner numbers, a step from it or
    /// one of its sections.
    After(Selector),
    /// What follows `head/`, a set of `kind`: a further step.
    Step { kind: Kind, head: String },
    /// A filter of a set of `kind`, after `head`, which ends in the `:` or
    /// `,` before it, and in `-` for a negated one.
    Filter { kind: Kind, head: String },
    /// Nothing completes, such as after a filtered entity.
    Nothing,
}

/// A word that completes a selector without naming one entity.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Word {
    pub text: String,
    pub names: Names,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Names {
    /// The set of a kind, alone or a step from an owner or a set.
    Set(Kind),
    Section(Section),
    Filter(Filter),
}

impl Typing {
    pub fn of(word: &str) -> Self {
        let (head, last) = match word.rsplit_once('/') {
            Some((head, last)) => (Some(head), last),
            None => (None, word),
        };
        if let Some(colon) = last.find(':') {
            let set = &word[..word.len() - last.len() + colon];
            return match Query::parse(set) {
                Ok(Query::Set(set)) => Self::Filter {
                    kind: set.kind(),
                    head: filter_head(word),
                },
                _ => Self::Nothing,
            };
        }
        let Some(head) = head else {
            return Self::Alone;
        };
        // After `//`, a step completes as after `/`, whose words name both.
        let head = head.strip_suffix('/').unwrap_or(head);
        if let Ok(owner) = Selector::parse(head) {
            return Self::After(owner);
        }
        match Query::parse(head) {
            Ok(Query::Set(set)) => Self::Step {
                kind: set.kind(),
                head: head.to_owned(),
            },
            _ => Self::Nothing,
        }
    }
}

/// `word` up to the separator before its last filter, with that filter's
/// `-` where it is negated.
fn filter_head(word: &str) -> String {
    let separator = word.rfind([':', ',']).unwrap_or_default();
    let negated = word[separator + 1..].starts_with('-');
    word[..separator + 1 + usize::from(negated)].to_owned()
}

impl Accepts {
    /// The words that complete `typing` here without reading any entity:
    /// the kinds alone and the steps a set takes, an owner's sections and
    /// a set's filters.
    pub fn words(self, typing: &Typing) -> Vec<Word> {
        match typing {
            Typing::Alone if self.sets => (self.kinds.iter())
                .filter(|kind| reached(**kind))
                .map(|kind| Word::set(kind.prefix().to_owned(), *kind))
                .collect(),
            Typing::After(owner) => {
                let steps = match self.sets {
                    true => self.steps_from(&owner.to_string(), owner.kind()),
                    false => Vec::new(),
                };
                let sections = (Section::of(owner.kind()).iter())
                    .filter(|_| self.sections)
                    .map(|section| Word {
                        text: format!("{owner}/{section}"),
                        names: Names::Section(*section),
                    });
                steps.into_iter().chain(sections).collect()
            }
            Typing::Step { kind, head } if self.sets => self.steps_from(head, *kind),
            Typing::Filter { kind, head } if self.sets => (kind.filters().iter())
                .map(|filter| Word {
                    text: format!("{head}{filter}"),
                    names: Names::Filter(*filter),
                })
                .collect(),
            Typing::Alone | Typing::Step { .. } | Typing::Filter { .. } | Typing::Nothing => {
                Vec::new()
            }
        }
    }

    /// The steps from `head`, of `kind`, that still lead to a kind taken
    /// here: to each kind, down its hierarchy with `//`, and up with `..`.
    fn steps_from(self, head: &str, kind: Kind) -> Vec<Word> {
        let mut words = Vec::new();
        for step in kind.steps().into_iter().filter(|step| self.leads(*step)) {
            words.push(Word::set(format!("{head}/{}", step.prefix()), step));
            if step.children().is_some() {
                words.push(Word::set(format!("{head}//{}", step.prefix()), step));
            }
        }
        if kind.children().is_some() && self.leads(kind) {
            words.push(Word::set(format!("{head}/.."), kind));
        }
        words
    }

    /// Whether a set of `kind`, or steps from it, are of a kind taken here.
    fn leads(self, kind: Kind) -> bool {
        let mut reached = vec![kind];
        let mut at = 0;
        while let Some(kind) = reached.get(at).copied() {
            if self.kinds.contains(&kind) {
                return true;
            }
            for step in kind.steps() {
                if !reached.contains(&step) {
                    reached.push(step);
                }
            }
            at += 1;
        }
        false
    }

    /// The kinds whose entities complete `typing` here: all of them alone,
    /// and after an owner those it numbers where the position takes them so.
    pub fn numbered(self, typing: &Typing) -> Vec<Kind> {
        let owned = |kind: &Kind| match typing {
            Typing::Alone => true,
            Typing::After(owner) => self.owned && kind.owner() == Some(owner.kind()),
            Typing::Step { .. } | Typing::Filter { .. } | Typing::Nothing => false,
        };
        self.kinds.iter().copied().filter(owned).collect()
    }
}

/// Whether a step leads to `kind`, which a set of it alone thus names.
fn reached(kind: Kind) -> bool {
    Relation::ALL
        .into_iter()
        .any(|relation| relation.step().1 == kind)
}

impl Word {
    fn set(text: String, kind: Kind) -> Self {
        Self {
            text,
            names: Names::Set(kind),
        }
    }
}

#[cfg(test)]
mod tests;
