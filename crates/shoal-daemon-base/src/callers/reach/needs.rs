use std::fmt::Display;

use shoal_ids::space_ids::SpaceId;

use shoal_protocol::config::permissions::PermissionKey;

use super::{Answer, Placement, Question, Stances, denied_by};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Need {
    Read(Reading),
    ReadControlled(Reading),
    Control,
    Own,
    Below,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reading {
    Only,
    Recording,
}

impl Need {
    pub fn reading(question: Question) -> Self {
        match question {
            Question::Read => Self::Read(Reading::Only),
            Question::Control => Self::ReadControlled(Reading::Only),
        }
    }

    pub fn question(self) -> Question {
        match self {
            Self::Read(_) => Question::Read,
            Self::ReadControlled(_) | Self::Control | Self::Own | Self::Below => Question::Control,
        }
    }

    pub fn reads(self) -> bool {
        match self {
            Self::Read(_) | Self::ReadControlled(_) => true,
            Self::Control | Self::Own | Self::Below => false,
        }
    }

    pub fn changes_nothing(self) -> bool {
        matches!(
            self,
            Self::Read(Reading::Only) | Self::ReadControlled(Reading::Only)
        )
    }

    pub fn settled(self, target: &Target) -> Option<Verdict> {
        let settled = match self {
            Self::Own => true,
            Self::Below => target.own || target.placement.within(Question::Control),
            _ => target.placement.within(self.question()),
        };
        settled.then(|| self.admits(Answer::Yes, true, target))
    }

    fn admits(self, answered: Answer, reads: bool, target: &Target) -> Verdict {
        if self.goes_on(answered == Answer::Yes, target) {
            return Verdict::Yes;
        }
        let question = self.question();
        let reason = match self {
            Self::Own => return Verdict::No(Reason::NotOwn.into()),
            Self::Below if target.own => return Verdict::No(Reason::Own.into()),
            _ if target.reads_worktree => Reason::Reader,
            _ => match answered {
                Answer::No(key) => Reason::Denied(key),
                Answer::Yes | Answer::Ask(_) => Reason::Outside,
            },
        };
        let refusal = Refusal {
            reason,
            names_coordinator: question == Question::Control && reads,
        };
        match answered {
            Answer::Ask(_) => Verdict::Ask(question, refusal),
            Answer::Yes | Answer::No(_) => Verdict::No(refusal),
        }
    }

    fn goes_on(self, answered_yes: bool, target: &Target) -> bool {
        match self {
            Self::Own => target.own,
            Self::Below if target.own => false,
            _ => answered_yes || (target.reads_worktree && self.reads()),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Target {
    pub placement: Placement,
    pub own: bool,
    pub reads_worktree: bool,
}

impl Target {
    pub fn own() -> Self {
        Self {
            placement: Placement {
                own_subtree: true,
                ..Placement::default()
            },
            own: true,
            reads_worktree: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Yes,
    Ask(Question, Refusal),
    No(Refusal),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Refusal {
    pub reason: Reason,
    pub names_coordinator: bool,
}

impl From<Reason> for Refusal {
    fn from(reason: Reason) -> Self {
        Self {
            reason,
            names_coordinator: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    Outside,
    Denied(PermissionKey),
    Reader,
    NotOwn,
    Own,
}

impl Reason {
    pub fn message(self, named: &impl Display) -> String {
        match self {
            Self::Outside => format!("space {named} is outside this space's scope"),
            Self::Denied(key) => denied_by(key, &Self::Outside.message(named)),
            Self::Reader => {
                "a reader changes nothing in the space whose worktree it reads".to_owned()
            }
            Self::NotOwn => format!(
                "space {named} is not this space's own; scoped processes do this only for their own space"
            ),
            Self::Own => format!(
                "space {named} is this space's own; scoped processes do this only for the spaces below their own"
            ),
        }
    }
}

impl Stances {
    pub fn meets(&self, need: Need, target: Target) -> Verdict {
        if let Some(settled) = need.settled(&target) {
            return settled;
        }
        let answered = self.answer(need.question(), target.placement);
        let reads = self.answer(Question::Read, target.placement) == Answer::Yes;
        need.admits(answered, reads, &target)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reach {
    pub need: Need,
    pub own: SpaceId,
    pub root: Option<SpaceId>,
    pub granted: Vec<SpaceId>,
    pub within: Option<Vec<SpaceId>>,
    pub read_worktrees: Vec<SpaceId>,
    pub confined: bool,
}

impl Reach {
    pub fn every_space(&self) -> bool {
        self.root.is_none()
    }

    pub fn roots(&self) -> Option<impl Iterator<Item = &SpaceId>> {
        let root = self.root.as_ref()?;
        Some(std::iter::once(root).chain(&self.granted))
    }

    pub fn takes_where(&self, id: &SpaceId, within: bool) -> bool {
        if !self.confined {
            return true;
        }
        let target = Target {
            placement: Placement::default(),
            own: id == &self.own,
            reads_worktree: self.read_worktrees.contains(id),
        };
        (self.need).goes_on(self.every_space() || within, &target)
    }

    pub fn takes(&self, id: &SpaceId) -> bool {
        let within = (self.within.as_ref()).is_some_and(|within| within.contains(id));
        self.takes_where(id, within)
    }
}

#[cfg(test)]
mod tests;
