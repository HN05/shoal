use crate::{Current, Kind, Query, Refusal, Selector};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Position {
    kinds: &'static [Kind],
}

impl Position {
    pub const fn of(kinds: &'static [Kind]) -> Self {
        assert!(!kinds.is_empty(), "a position takes some kind");
        Self { kinds }
    }

    pub const fn kinds(self) -> &'static [Kind] {
        self.kinds
    }

    pub fn parse(self, text: &str) -> Result<Selector, Refusal> {
        let selector = match (self.kinds, bare_number(text)) {
            ([kind], Some(number)) => {
                Selector::of(*kind, None, number).ok_or_else(|| match kind.within() {
                    [] => Refusal::TooLarge(text.to_owned()),
                    _ => Refusal::Within {
                        text: text.to_owned(),
                        kind: *kind,
                    },
                })?
            }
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

    pub fn parse_current(self, text: &str) -> Option<Result<Current, Refusal>> {
        let current = match Current::parse(text)? {
            Ok(current) => current,
            Err(refusal) => return Some(Err(refusal)),
        };
        let fits = (current.kinds().iter()).any(|kind| self.kinds.contains(kind));
        Some(match fits {
            true => Ok(current),
            false => Err(Refusal::CurrentKind {
                text: text.to_owned(),
                kinds: self.kinds.to_vec(),
            }),
        })
    }

    fn check(self, text: &str, selector: Selector) -> Result<Selector, Refusal> {
        match self.kinds.contains(&selector.kind()) {
            true => Ok(selector),
            false if selector == Selector::ThisMachine => Err(Refusal::CurrentKind {
                text: text.to_owned(),
                kinds: self.kinds.to_vec(),
            }),
            false => Err(Refusal::Kind {
                text: text.to_owned(),
                given: selector.kind(),
                number: selector.number(),
                kinds: self.kinds.to_vec(),
            }),
        }
    }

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

fn bare_number(text: &str) -> Option<u64> {
    let digits = !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    digits.then(|| text.parse().ok()).flatten()
}

#[cfg(test)]
mod tests;
