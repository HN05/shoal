use crate::{Kind, Query, Refusal, Selector};

/// Where a command takes a selector, and the kinds that fit there. A
/// position that takes one kind takes a bare number as that kind's, flags
/// included: `shoal attach 12`, `--repo 12`. Where several fit, a selector
/// needs its prefix.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Position {
    kinds: &'static [Kind],
}

impl Position {
    /// The position of `kinds`, of which it takes at least one.
    pub const fn of(kinds: &'static [Kind]) -> Self {
        assert!(!kinds.is_empty(), "a position takes some kind");
        Self { kinds }
    }

    pub const fn kinds(self) -> &'static [Kind] {
        self.kinds
    }

    /// The selector `text` names here, refused before anything resolves
    /// when its kind does not fit.
    pub fn parse(self, text: &str) -> Result<Selector, Refusal> {
        let selector = match (self.kinds, bare_number(text)) {
            ([kind], Some(number)) => Selector::of(*kind, None, number)
                .ok_or_else(|| Refusal::TooLarge(text.to_owned()))?,
            (kinds, Some(number)) => {
                return Err(Refusal::NoKind {
                    text: text.to_owned(),
                    number,
                    kinds: kinds.to_vec(),
                });
            }
            (_, None) => Selector::parse(text).map_err(|refusal| self.narrowed(refusal))?,
        };
        self.check(text, selector)
    }

    /// What `text` names here, one entity or a set, refused before
    /// anything resolves when its kind does not fit.
    pub fn parse_query(self, text: &str) -> Result<Query, Refusal> {
        if bare_number(text).is_some() {
            return self.parse(text).map(Query::One);
        }
        match Query::parse(text).map_err(|refusal| self.narrowed(refusal))? {
            Query::One(selector) => self.check(text, selector).map(Query::One),
            Query::Set(set) if self.kinds.contains(&set.kind()) => Ok(Query::Set(set)),
            Query::Set(set) => Err(Refusal::SetKind {
                text: text.to_owned(),
                given: set.kind(),
                kinds: self.kinds.to_vec(),
            }),
        }
    }

    /// `selector`, which `text` spelt, when its kind fits here.
    fn check(self, text: &str, selector: Selector) -> Result<Selector, Refusal> {
        match self.kinds.contains(&selector.kind()) {
            true => Ok(selector),
            false => Err(Refusal::Kind {
                text: text.to_owned(),
                given: selector.kind(),
                number: selector.number(),
                kinds: self.kinds.to_vec(),
            }),
        }
    }

    /// `refusal` with the kinds that fit here, where it lists kinds.
    fn narrowed(self, refusal: Refusal) -> Refusal {
        match refusal {
            Refusal::NoKind { text, number, .. } => Refusal::NoKind {
                text,
                number,
                kinds: self.kinds.to_vec(),
            },
            other => other,
        }
    }
}

/// The number `text` is when it is only digits.
fn bare_number(text: &str) -> Option<u64> {
    let digits = !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    digits.then(|| text.parse().ok()).flatten()
}

#[cfg(test)]
mod tests;
