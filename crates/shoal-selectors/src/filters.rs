use std::fmt;

use crate::{Kind, Refusal};

/// A state a set filters its members by, or a path the entity it names. One name means the same on every
/// kind that has it, and each kind takes the closed set [`Kind::filters`]
/// lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Filter {
    Working,
    Waiting,
    Idle,
    Stopped,
    Queued,
    Blocked,
    Ready,
    Done,
    Online,
    Offline,
    Open,
    Draft,
    Merged,
    Closed,
    Passing,
    Failing,
    Pending,
    Finished,
    Running,
    Passed,
    Failed,
    Cancelled,
    Resolved,
    Unread,
    Read,
}

impl Filter {
    pub const ALL: [Self; 25] = [
        Self::Working,
        Self::Waiting,
        Self::Idle,
        Self::Stopped,
        Self::Queued,
        Self::Blocked,
        Self::Ready,
        Self::Done,
        Self::Online,
        Self::Offline,
        Self::Open,
        Self::Draft,
        Self::Merged,
        Self::Closed,
        Self::Passing,
        Self::Failing,
        Self::Pending,
        Self::Finished,
        Self::Running,
        Self::Passed,
        Self::Failed,
        Self::Cancelled,
        Self::Resolved,
        Self::Unread,
        Self::Read,
    ];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Working => "working",
            Self::Waiting => "waiting",
            Self::Idle => "idle",
            Self::Stopped => "stopped",
            Self::Queued => "queued",
            Self::Blocked => "blocked",
            Self::Ready => "ready",
            Self::Done => "done",
            Self::Online => "online",
            Self::Offline => "offline",
            Self::Open => "open",
            Self::Draft => "draft",
            Self::Merged => "merged",
            Self::Closed => "closed",
            Self::Passing => "passing",
            Self::Failing => "failing",
            Self::Pending => "pending",
            Self::Finished => "finished",
            Self::Running => "running",
            Self::Passed => "passed",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
            Self::Resolved => "resolved",
            Self::Unread => "unread",
            Self::Read => "read",
        }
    }

    fn named(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|filter| filter.name() == name)
    }
}

impl Kind {
    pub const fn filters(self) -> &'static [Filter] {
        use Filter::*;
        match self {
            Self::Space => &[
                Working, Waiting, Idle, Stopped, Queued, Blocked, Ready, Done,
            ],
            Self::Machine => &[Online, Offline],
            Self::Pr => &[
                Open, Draft, Merged, Closed, Passing, Failing, Pending, Queued,
            ],
            Self::Issue => &[Open, Closed],
            Self::Ci => &[Queued, Running, Passed, Failed, Cancelled],
            Self::Thread => &[Open, Resolved, Waiting],
            Self::Alert => &[Unread, Read],
            Self::Review => &[Pending, Finished, Cancelled],
            Self::Repository | Self::Approval | Self::Post => &[],
        }
    }
}

impl fmt::Display for Filter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Term {
    pub filter: Filter,
    pub negated: bool,
}

/// What a set keeps of its members: each `:` clause must hold, and a
/// clause holds when any of its `,` terms does. `:failing,pending:-draft`
/// keeps what fails or is pending, and is no draft.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Filters {
    pub(crate) clauses: Vec<Vec<Term>>,
}

impl Filters {
    pub fn labels_keep(text: &str, has: impl Fn(&str) -> bool) -> bool {
        text.split(':').all(|clause| {
            clause.split(',').any(|term| {
                let (negated, name) = Term::parts(term);
                has(name) != negated
            })
        })
    }

    pub fn any(filters: &[Filter]) -> Self {
        let terms = (filters.iter())
            .map(|&filter| Term {
                filter,
                negated: false,
            })
            .collect();
        Self {
            clauses: vec![terms],
        }
    }

    pub fn clauses(&self) -> &[Vec<Term>] {
        &self.clauses
    }

    pub fn keeps(&self, holds: impl Fn(Filter) -> bool) -> bool {
        (self.clauses.iter())
            .all(|clause| (clause.iter()).any(|term| holds(term.filter) != term.negated))
    }

    pub fn requires(&self, filter: Filter) -> bool {
        (self.clauses.iter())
            .any(|clause| (clause.iter()).all(|term| term.filter == filter && !term.negated))
    }

    pub fn named(&self) -> impl Iterator<Item = Filter> + '_ {
        self.clauses.iter().flatten().map(|term| term.filter)
    }

    pub(crate) fn parse(whole: &str, kind: Kind, text: &str) -> Result<Self, Refusal> {
        let clauses = (text.split(':'))
            .map(|clause| {
                (clause.split(','))
                    .map(|term| Term::parse(whole, kind, term))
                    .collect::<Result<Vec<_>, _>>()
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self { clauses })
    }
}

impl Term {
    fn parts(text: &str) -> (bool, &str) {
        match text.strip_prefix('-') {
            Some(name) => (true, name),
            None => (false, text),
        }
    }

    fn parse(whole: &str, kind: Kind, text: &str) -> Result<Self, Refusal> {
        let (negated, name) = Self::parts(text);
        match Filter::named(name).filter(|filter| kind.filters().contains(filter)) {
            Some(filter) => Ok(Self { filter, negated }),
            None => Err(Refusal::Filter {
                text: whole.to_owned(),
                kind,
                name: name.to_owned(),
            }),
        }
    }
}

impl fmt::Display for Term {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.negated {
            f.write_str("-")?;
        }
        f.write_str(self.filter.name())
    }
}

impl fmt::Display for Filters {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for clause in &self.clauses {
            f.write_str(":")?;
            for (index, term) in clause.iter().enumerate() {
                if index > 0 {
                    f.write_str(",")?;
                }
                write!(f, "{term}")?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
