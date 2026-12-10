use std::fmt;

use crate::{Kind, Refusal};

/// A state a set filters its members by. One name means the same on every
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
    Running,
    Passed,
    Failed,
    Cancelled,
    Resolved,
    Unread,
    Read,
}

impl Filter {
    pub const ALL: [Self; 24] = [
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
    /// The states a set of this kind filters by.
    pub const fn filters(self) -> &'static [Filter] {
        use Filter::*;
        match self {
            Self::Space => &[
                Working, Waiting, Idle, Stopped, Queued, Blocked, Ready, Done,
            ],
            Self::Machine => &[Online, Offline],
            Self::Pr => &[Open, Draft, Merged, Closed, Passing, Failing, Pending],
            Self::Issue => &[Open, Closed],
            Self::Ci => &[Queued, Running, Passed, Failed, Cancelled],
            Self::Thread => &[Open, Resolved, Waiting],
            Self::Alert => &[Unread, Read],
            Self::Repository | Self::Approval => &[],
        }
    }
}

impl fmt::Display for Filter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// A filter or its negation, which `-` spells: `-done`.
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
    /// The filters that keep a member where any of `filters` holds.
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

    /// Whether a member of which `holds` tells each state keeps its place.
    pub fn keeps(&self, holds: impl Fn(Filter) -> bool) -> bool {
        (self.clauses.iter())
            .all(|clause| (clause.iter()).any(|term| holds(term.filter) != term.negated))
    }

    /// Whether every member it keeps matches `filter`: one clause holds
    /// only where `filter` does.
    pub fn requires(&self, filter: Filter) -> bool {
        (self.clauses.iter())
            .any(|clause| (clause.iter()).all(|term| term.filter == filter && !term.negated))
    }

    /// Every filter a clause names, which a resolver reads the state of.
    pub fn named(&self) -> impl Iterator<Item = Filter> + '_ {
        self.clauses.iter().flatten().map(|term| term.filter)
    }

    /// The filters `text` spells after a set's first `:`, each of which
    /// `kind` takes, in the selector `whole`.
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
    fn parse(whole: &str, kind: Kind, text: &str) -> Result<Self, Refusal> {
        let (negated, name) = match text.strip_prefix('-') {
            Some(name) => (true, name),
            None => (false, text),
        };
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

/// Prints each clause after its `:`.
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
