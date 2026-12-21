use std::fmt::Display;

use shoal_ids::space_ids::SpaceId;

use shoal_protocol::config::permissions::PermissionKey;

use super::{Answer, Placement, Question, Stances, denied_by};

/// What a request needs of the space it targets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Need {
    /// It reads the space, which its caller reads.
    Read(Reading),
    /// It reads what only a caller that controls the space reads.
    ReadControlled(Reading),
    /// It changes the space, which its caller controls.
    Control,
    /// It acts for its caller's own space only.
    Own,
    /// It acts on a space below its caller's own, which its caller
    /// controls, never its own.
    Below,
}

/// What a request that reads a space does besides.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reading {
    /// Nothing at all, which a read-only scope may send.
    Only,
    /// It records something on the way, such as marking what it read,
    /// handing out a login or saving a file, which a read-only scope may
    /// not send.
    Recording,
}

impl Need {
    /// The need of a request that only reads what `question` lets its
    /// caller read, as a listing by that question shows.
    pub fn reading(question: Question) -> Self {
        match question {
            Question::Read => Self::Read(Reading::Only),
            Question::Control => Self::ReadControlled(Reading::Only),
        }
    }

    /// The question whose answer for the space lets its caller go on.
    pub fn question(self) -> Question {
        match self {
            Self::Read(_) => Question::Read,
            Self::ReadControlled(_) | Self::Control | Self::Own | Self::Below => Question::Control,
        }
    }

    /// Whether it only reads the space, which a space whose worktree the
    /// caller's space reads also allows.
    pub fn reads(self) -> bool {
        match self {
            Self::Read(_) | Self::ReadControlled(_) => true,
            Self::Control | Self::Own | Self::Below => false,
        }
    }

    /// Whether it changes nothing at all, which a read-only scope may send.
    pub fn changes_nothing(self) -> bool {
        matches!(
            self,
            Self::Read(Reading::Only) | Self::ReadControlled(Reading::Only)
        )
    }

    /// What it decides for a space that lies as `target` says whatever the
    /// caller holds, as for one in its own subtree; none where that takes
    /// the caller's stances.
    pub fn settled(self, target: &Target) -> Option<Verdict> {
        let settled = match self {
            Self::Own => true,
            Self::Below => target.own || target.placement.within(Question::Control),
            _ => target.placement.within(self.question()),
        };
        settled.then(|| self.admits(Answer::Yes, true, target))
    }

    /// What it decides for a space that lies as `target` says, where its
    /// caller `answered` its question as given and `reads` the space.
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

    /// Whether it goes on in a space that lies as `target` says, where its
    /// caller's answer to its question is yes as `answered_yes` says.
    fn goes_on(self, answered_yes: bool, target: &Target) -> bool {
        match self {
            Self::Own => target.own,
            Self::Below if target.own => false,
            _ => answered_yes || (target.reads_worktree && self.reads()),
        }
    }
}

/// Where the space a request targets lies for its caller.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Target {
    /// Where it lies toward the caller's subtree and grants.
    pub placement: Placement,
    /// It is the caller's own space.
    pub own: bool,
    /// The caller's space reads its worktree.
    pub reads_worktree: bool,
}

impl Target {
    /// The caller's own space.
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

/// What a request may do in the space it targets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Yes,
    /// Not until an approval under the question's permission, which binds
    /// the caller's command and the space, lets its command take it.
    Ask(Question, Refusal),
    No(Refusal),
}

/// Why a request may not go on in the space it targets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Refusal {
    pub reason: Reason,
    /// The caller reads the space it may not control, so the refusal names
    /// who coordinates it, whom to ask instead.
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

/// The reason of a [`Refusal`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    /// The space is outside what the caller reaches without an approval.
    Outside,
    /// The space is outside the caller's subtree and grants, where the
    /// permission is `deny`.
    Denied(PermissionKey),
    /// The caller's space reads the space's worktree, which a request that
    /// changes the space may not take.
    Reader,
    /// The space is not the caller's own, which the request needs.
    NotOwn,
    /// The space is the caller's own, which the request needs a space
    /// below.
    Own,
}

impl Reason {
    /// The refusal of the space `named`.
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
    /// What a request that needs `need` may do in a space that lies as
    /// `target` says.
    pub fn meets(&self, need: Need, target: Target) -> Verdict {
        if let Some(settled) = need.settled(&target) {
            return settled;
        }
        let answered = self.answer(need.question(), target.placement);
        let reads = self.answer(Question::Read, target.placement) == Answer::Yes;
        need.admits(answered, reads, &target)
    }
}

/// The spaces that meet a need for a caller, which a listing shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reach {
    pub need: Need,
    /// The caller's own space.
    pub own: SpaceId,
    /// The space whose subtree the caller takes for the need's question;
    /// none where it takes every space.
    pub root: Option<SpaceId>,
    /// The spaces outside that subtree whose subtrees approvals of its
    /// command let it take for the question.
    pub granted: Vec<SpaceId>,
    /// This machine's spaces within those subtrees, through spaces on
    /// other machines too; none where it takes every space.
    pub within: Option<Vec<SpaceId>>,
    /// The spaces whose worktrees the caller's space reads.
    pub read_worktrees: Vec<SpaceId>,
    /// The caller's scope confines its requests, as the user's does not.
    pub confined: bool,
}

impl Reach {
    /// Whether the caller takes every space for the need's question.
    pub fn every_space(&self) -> bool {
        self.root.is_none()
    }

    /// The roots of the subtrees the caller takes for the need's question:
    /// its own reach's, then those approvals of its command let it take;
    /// none where it takes every space.
    pub fn roots(&self) -> Option<impl Iterator<Item = &SpaceId>> {
        let root = self.root.as_ref()?;
        Some(std::iter::once(root).chain(&self.granted))
    }

    /// Whether the caller meets the need for the space `id`, which lies in
    /// one of the subtrees it takes where `within` says so.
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

    /// Whether the caller meets the need for this machine's space `id`.
    pub fn takes(&self, id: &SpaceId) -> bool {
        let within = (self.within.as_ref()).is_some_and(|within| within.contains(id));
        self.takes_where(id, within)
    }
}

#[cfg(test)]
mod tests;
