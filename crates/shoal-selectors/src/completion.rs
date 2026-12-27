use crate::paths::{names_member, opens_entry, segments};
use crate::{Filter, Kind, LeaseKind, Path, Property, Query, Section, Selector};

mod conditions;
pub use conditions::Condition;

/// What a position takes, as completion offers it: selectors of its kinds,
/// and where it takes them, sets and an entity's members.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Accepts {
    pub kinds: &'static [Kind],
    /// Whether it takes a set, such as `pr` or `m1/s:-done`.
    pub sets: bool,
    /// Whether it takes paths to members: a section of an entity, such as
    /// `s12/progress`, one entry of it, or properties, such as `m/name`.
    pub members: bool,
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
    /// one of its members.
    After(Selector),
    /// What follows `head/`, sets of `kinds`: a further step or a property.
    Step { kinds: Vec<Kind>, head: String },
    /// What follows `s./`, the current entity of `kind`: a member of it.
    Current { kind: Kind, head: String },
    /// What follows the group of properties `group` of entities of
    /// `kinds`, such as `m1/memory/`, which `head` ends in.
    Group {
        kinds: Vec<Kind>,
        group: Vec<String>,
        head: String,
    },
    /// A sibling of the words `taken`, after `head`, which ends in the `,`
    /// before it.
    Sibling {
        kinds: Vec<Kind>,
        group: Vec<String>,
        taken: Vec<String>,
        head: String,
    },
    /// A filter of an entity or a set of `kind`, after `head`, which ends in the `:` or
    /// `,` before it, and in `-` for a negated one.
    Filter { kind: Kind, head: String },
    /// A word of a condition on an entity or a set, after its `[`.
    Condition(Condition),
    /// The name of an entry of a section of `owner`, after
    /// `owner/section/`.
    Entry { owner: Selector, section: Section },
    /// Nothing completes, such as after a condition.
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
    Property(Property),
    /// Properties below one word, such as `memory`.
    Group,
    Filter(Filter),
    /// A literal of a condition: a size in a unit, or `true` or `false`.
    Literal,
}

/// The owner and the section of the segments `before` a name that a path
/// goes on with, such as `s12/files/` or `s12/resources/devices/`.
fn entered<'a>(before: &'a [&'a str]) -> Option<(&'a [&'a str], &'a str)> {
    let leases = |word: &&str| {
        let kind = Section::of_word(word).and_then(LeaseKind::of);
        kind.map_or(0, |kind| kind.naming().words())
    };
    let at = (before.iter())
        .position(|word| opens_entry(word) || leases(word) > 0)
        .filter(|at| *at > 0)?;
    let named = before.len() - at - 1;
    (named == 0 || named < leases(&before[at])).then(|| (&before[..at], before[at]))
}

impl Typing {
    pub fn of(word: &str) -> Self {
        if let Some(open) = conditions::unclosed(word) {
            return Condition::of(word, open).map_or(Self::Nothing, Self::Condition);
        }
        let Ok(segments) = segments(word) else {
            return Self::Nothing;
        };
        let Some((last, before)) = segments.split_last() else {
            return Self::Nothing;
        };
        if let Some((owner, section)) = entered(before) {
            let owner = Selector::parse(&owner.join("/")).ok();
            return match (owner, Section::of_word(section)) {
                (Some(owner), Some(section)) if section.held_by(owner.kind()) => {
                    Self::Entry { owner, section }
                }
                _ => Self::Nothing,
            };
        }
        if last.contains('[') {
            return Self::Nothing;
        }
        if let Some(colon) = last.find(':') {
            let narrowed = &word[..word.len() - last.len() + colon];
            return match Query::parse(narrowed) {
                Ok(narrowed) => Self::Filter {
                    kind: narrowed.kind(),
                    head: filter_head(word),
                },
                Err(_) => Self::Nothing,
            };
        }
        if before.is_empty() {
            return Self::Alone;
        }
        // After `//`, a step completes as after `/`, whose words name both.
        let head = before.join("/");
        let head = head.strip_suffix('/').unwrap_or(&head).to_owned();
        if let Some(comma) = last.rfind(',') {
            let Some(Reached { kinds, group }) = Reached::by(before) else {
                return Self::Nothing;
            };
            return Self::Sibling {
                kinds,
                group,
                taken: last[..comma].split(',').map(str::to_owned).collect(),
                head: word[..word.len() - last.len() + comma + 1].to_owned(),
            };
        }
        if let Ok(owner) = Selector::parse(&head) {
            return Self::After(owner);
        }
        let current = crate::Current::parse(&head).and_then(Result::ok);
        if let Some(current) = current {
            return match current.kind() {
                Some(kind) => Self::Current { kind, head },
                None => Self::Nothing,
            };
        }
        match Reached::by(before) {
            Some(Reached { kinds, group }) if group.is_empty() => Self::Step { kinds, head },
            Some(Reached { kinds, group }) => Self::Group { kinds, group, head },
            None => Self::Nothing,
        }
    }
}

/// What the whole segments before a word reach: the kinds of the entities
/// they name, one per sibling, and the words of a group of properties
/// after them.
struct Reached {
    kinds: Vec<Kind>,
    group: Vec<String>,
}

impl Reached {
    fn by(segments: &[&str]) -> Option<Self> {
        let at = (segments.iter())
            .position(|segment| names_member(segment))
            .unwrap_or(segments.len());
        let (entities, group) = segments.split_at(at);
        if Property::under(group).is_empty() {
            return None;
        }
        let entities = entities.join("/");
        let entities = entities.strip_suffix('/').unwrap_or(&entities);
        let mut kinds = Vec::new();
        for path in Path::parse_all(entities).ok()? {
            let kind = path.kind().filter(|_| path.member.is_none())?;
            if !kinds.contains(&kind) {
                kinds.push(kind);
            }
        }
        Some(Self {
            kinds,
            group: group.iter().map(|word| (*word).to_owned()).collect(),
        })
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
    /// the kinds alone and the steps a set takes, an owner's members, a
    /// set's filters and what its condition compares.
    pub fn words(self, typing: &Typing) -> Vec<Word> {
        match typing {
            Typing::Alone if self.sets => (self.kinds.iter())
                .filter(|kind| kind.forms_sets())
                .map(|kind| Word::set(kind.prefix().to_owned(), *kind))
                .collect(),
            Typing::After(owner) => {
                let (head, kind) = (owner.to_string(), owner.kind());
                let mut words = self.steps_from(&head, &[kind]);
                words.extend(self.members_of(&head, &[kind]));
                words
            }
            Typing::Step { kinds, head } => {
                let mut words = self.steps_from(head, kinds);
                words.extend(self.members_of(head, kinds));
                words
            }
            Typing::Current { kind, head } => self.members_of(head, &[*kind]),
            Typing::Group { kinds, group, head } => {
                self.properties(kinds, group, &format!("{head}/"))
            }
            Typing::Sibling {
                kinds,
                group,
                taken,
                head,
            } => self.siblings(kinds, group, taken, head),
            Typing::Filter { kind, head } if self.sets => (kind.filters().iter())
                .map(|filter| Word {
                    text: format!("{head}{filter}"),
                    names: Names::Filter(*filter),
                })
                .collect(),
            Typing::Condition(condition) if self.sets => condition.words(),
            Typing::Alone | Typing::Filter { .. } | Typing::Condition(_) => Vec::new(),
            Typing::Entry { .. } | Typing::Nothing => Vec::new(),
        }
    }

    /// The steps from `head`, of each of `kinds`, that still lead to a kind
    /// taken here: to each kind, down its hierarchy with `//`, and up with
    /// `..`.
    fn steps_from(self, head: &str, kinds: &[Kind]) -> Vec<Word> {
        let Some((first, others)) = kinds.split_first().filter(|_| self.sets) else {
            return Vec::new();
        };
        (first.onward().into_iter())
            .filter(|(_, to)| self.leads(*to))
            .filter(|(step, _)| {
                let takes = |kind: &Kind| kind.onward().iter().any(|(other, _)| other == step);
                others.iter().all(takes)
            })
            .map(|(step, to)| Word::set(format!("{head}/{step}"), to))
            .collect()
    }

    /// The properties and sections that each of `kinds` holds, at `head`.
    fn members_of(self, head: &str, kinds: &[Kind]) -> Vec<Word> {
        let mut words = self.properties(kinds, &[], &format!("{head}/"));
        words.extend(self.sections(kinds, &format!("{head}/")));
        words
    }

    /// The sections that each of `kinds` holds, after `head`.
    fn sections(self, kinds: &[Kind], head: &str) -> Vec<Word> {
        let Some((first, others)) = kinds.split_first().filter(|_| self.members) else {
            return Vec::new();
        };
        (Section::named(*first).into_iter())
            .filter(|section| others.iter().all(|kind| section.held_by(*kind)))
            .map(|section| Word {
                text: format!("{head}{section}"),
                names: Names::Section(section),
            })
            .collect()
    }

    /// The properties below `group` that each of `kinds` holds, with the
    /// rest of their paths after `head`.
    fn properties(self, kinds: &[Kind], group: &[String], head: &str) -> Vec<Word> {
        self.held(kinds, group)
            .into_iter()
            .map(|property| Word {
                text: format!("{head}{}", property.words()[group.len()..].join("/")),
                names: Names::Property(property),
            })
            .collect()
    }

    fn held(self, kinds: &[Kind], group: &[String]) -> Vec<Property> {
        let words: Vec<&str> = group.iter().map(String::as_str).collect();
        let held = |property: &Property| {
            property.words().len() > words.len()
                && (kinds.iter()).all(|kind| Property::of(*kind).contains(property))
        };
        match self.members {
            true => Property::under(&words).into_iter().filter(held).collect(),
            false => Vec::new(),
        }
    }

    /// The words beside `taken`, of the same sort as its first: paths name
    /// sets, or properties and sections. A sibling is one word, since a `/`
    /// after it would follow each of them. A position without members takes
    /// one set, so no siblings.
    fn siblings(self, kinds: &[Kind], group: &[String], taken: &[String], head: &str) -> Vec<Word> {
        let Some(first) = taken.first().filter(|_| self.members) else {
            return Vec::new();
        };
        let mut words: Vec<Word> = Vec::new();
        if Kind::of_prefix(first).is_some() && group.is_empty() {
            // Each sibling follows the same `/`, or the same `//` down a
            // hierarchy, which only some kinds have.
            let down = head.trim_end_matches(|c| c != '/').ends_with("//");
            for mut word in self.steps_from("", kinds) {
                let step = match down {
                    true => word.text.strip_prefix("//"),
                    false => word.text.strip_prefix('/'),
                };
                if let Some(step) = step.filter(|step| Kind::of_prefix(step).is_some()) {
                    word.text = step.to_owned();
                    words.push(word);
                }
            }
        } else if first != ".." {
            for property in self.held(kinds, group) {
                let rest = &property.words()[group.len()..];
                let names = match rest {
                    [_] => Names::Property(property),
                    _ => Names::Group,
                };
                if !words.iter().any(|word| word.text == rest[0]) {
                    words.push(Word {
                        text: rest[0].to_owned(),
                        names,
                    });
                }
            }
            if group.is_empty() {
                words.extend(self.sections(kinds, ""));
            }
        }
        words.retain(|word| !taken.contains(&word.text));
        for word in &mut words {
            word.text.insert_str(0, head);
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
            _ => false,
        };
        self.kinds.iter().copied().filter(owned).collect()
    }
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
