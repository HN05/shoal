use shoal_ids::space_ids::SpaceId;
use shoal_ids::worktree_ids::WorktreeId;
use shoal_protocol::approvals::{Asking, Reached};
use shoal_protocol::config::permissions::PermissionKey;
use shoal_protocol::model::Access;

use super::{Answer, Placement, Question, Stances};

/// A space's access to a worktree, as the subsystem that keeps accesses
/// reports it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpaceAccess {
    pub space: SpaceId,
    pub access: Access,
    pub hold: bool,
}

impl SpaceAccess {
    /// The accessor this access makes of a space that lies at `placement`.
    pub fn at(self, placement: Placement) -> Accessor {
        Accessor {
            space: self.space,
            access: self.access,
            hold: self.hold,
            placement,
        }
    }
}

/// A space with access to the worktree a question names, with where it
/// lies for the caller.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Accessor {
    pub space: SpaceId,
    pub access: Access,
    pub hold: bool,
    pub placement: Placement,
}

/// What a question about a worktree reads of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccessedWorktree {
    pub id: WorktreeId,
    /// Each space with access to it.
    pub accessors: Vec<Accessor>,
    /// What approvals of the caller's command take of the worktree itself,
    /// by its ID; it lies in no subtree.
    pub granted: Placement,
}

/// An access the caller gives the space `to`, which lies for the caller as
/// `placement` says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Giving {
    pub to: SpaceId,
    pub placement: Placement,
    pub access: Access,
    pub hold: bool,
}

/// What the caller may do: at once, once approvals of its command take
/// what `Ask` names, or not at all, as the permission in `No` denies.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    Yes,
    Ask(Vec<Asking>),
    No(PermissionKey),
}

impl Decision {
    /// Both this decision and `other`: no where either is no, else what
    /// both ask.
    fn and(self, other: Self) -> Self {
        match (self, other) {
            (Self::No(key), _) | (_, Self::No(key)) => Self::No(key),
            (Self::Ask(mut asking), Self::Ask(more)) => {
                for more in more {
                    if !asking.contains(&more) {
                        asking.push(more);
                    }
                }
                Self::Ask(asking)
            }
            (Self::Ask(asking), Self::Yes) | (Self::Yes, Self::Ask(asking)) => Self::Ask(asking),
            (Self::Yes, Self::Yes) => Self::Yes,
        }
    }

    /// The decision `answer` gives to `question` about `reached`.
    fn of(answer: Answer, question: Question, reached: Reached) -> Self {
        match answer {
            Answer::Yes => Self::Yes,
            Answer::Ask(_) => Self::Ask(vec![Asking { question, reached }]),
            Answer::No(key) => Self::No(key),
        }
    }
}

/// Whether the caller removes a worktree for every space that holds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Removal {
    Yes,
    /// Once approvals take each holder that `Ask` names.
    Ask(Vec<Asking>),
    /// Not while the holders `others` hold it, which the caller may not
    /// control as its permission `denied_by` says: they release it
    /// themselves.
    Refused {
        others: Vec<SpaceId>,
        denied_by: PermissionKey,
    },
}

impl Stances {
    /// Whether the caller reads `worktree`: as it reads any space with
    /// access to it, or as an approval takes the worktree. An approval
    /// asked binds the worktree.
    pub fn reads_worktree(&self, worktree: &AccessedWorktree) -> Decision {
        self.through(worktree, Question::Read, |_| true)
    }

    /// Whether the caller controls `worktree`, which write access and holds
    /// need: as it controls a space with write access to it, or as an
    /// approval takes the worktree.
    pub fn controls_worktree(&self, worktree: &AccessedWorktree) -> Decision {
        self.through(worktree, Question::Control, |accessor| {
            accessor.access == Access::Write
        })
    }

    /// Whether the caller gives a space access to `worktree` as `giving`
    /// says: it controls that space, and reads the worktree for read access
    /// without a hold, else controls it, so access passed on is never wider
    /// than one the caller has itself.
    pub fn gives_access(&self, worktree: &AccessedWorktree, giving: &Giving) -> Decision {
        let to = self.answer(Question::Control, giving.placement);
        let to = Decision::of(to, Question::Control, giving.to.clone().into());
        let needed = match (giving.access, giving.hold) {
            (Access::Read, false) => self.reads_worktree(worktree),
            (Access::Read, true) | (Access::Write, _) => self.controls_worktree(worktree),
        };
        to.and(needed)
    }

    /// Whether the caller removes `worktree` for every space: it controls
    /// each space that holds it. An approval asked binds each holder.
    pub fn removes_worktree(&self, worktree: &AccessedWorktree) -> Removal {
        let (mut asking, mut others, mut denied_by) = (Vec::new(), Vec::new(), None);
        for holder in worktree.accessors.iter().filter(|accessor| accessor.hold) {
            match self.answer(Question::Control, holder.placement) {
                Answer::Yes => {}
                Answer::Ask(_) => asking.push(Asking {
                    question: Question::Control,
                    reached: holder.space.clone().into(),
                }),
                Answer::No(key) => {
                    others.push(holder.space.clone());
                    denied_by = Some(key);
                }
            }
        }
        match (denied_by, asking.is_empty()) {
            (Some(denied_by), _) => Removal::Refused { others, denied_by },
            (None, false) => Removal::Ask(asking),
            (None, true) => Removal::Yes,
        }
    }

    /// The answer to `question` for `worktree` through the spaces with
    /// access to it that `counts` keeps: yes where any is yes, else what
    /// the worktree itself would ask. A worktree no such space reaches lies
    /// outside every subtree.
    fn through(
        &self,
        worktree: &AccessedWorktree,
        question: Question,
        counts: impl Fn(&Accessor) -> bool,
    ) -> Decision {
        if worktree.granted.within(question) {
            return Decision::Yes;
        }
        let best = (worktree.accessors.iter())
            .filter(|accessor| counts(accessor))
            .map(|accessor| self.answer(question, accessor.placement))
            .fold(self.answer(question, Placement::default()), better);
        Decision::of(best, question, worktree.id.clone().into())
    }
}

/// The answer of `a` and `b` that lets the caller do more.
fn better(a: Answer, b: Answer) -> Answer {
    let rank = |answer: &Answer| match answer {
        Answer::Yes => 2,
        Answer::Ask(_) => 1,
        Answer::No(_) => 0,
    };
    if rank(&b) > rank(&a) { b } else { a }
}

#[cfg(test)]
mod tests;
