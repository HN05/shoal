use shoal_ids::space_ids::SpaceId;
use shoal_ids::worktree_ids::WorktreeId;
use shoal_protocol::approvals::{Asking, Reached};
use shoal_protocol::config::permissions::PermissionKey;
use shoal_protocol::model::Access;

use super::{Answer, Placement, Question, Stances};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpaceAccess {
    pub space: SpaceId,
    pub access: Access,
    pub hold: bool,
}

impl SpaceAccess {
    pub fn at(self, placement: Placement) -> Accessor {
        Accessor {
            space: self.space,
            access: self.access,
            hold: self.hold,
            placement,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Accessor {
    pub space: SpaceId,
    pub access: Access,
    pub hold: bool,
    pub placement: Placement,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccessedWorktree {
    pub id: WorktreeId,
    pub accessors: Vec<Accessor>,
    pub granted: Placement,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Giving {
    pub to: SpaceId,
    pub placement: Placement,
    pub access: Access,
    pub hold: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    Yes,
    Ask(Vec<Asking>),
    No(PermissionKey),
}

impl Decision {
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

    fn of(answer: Answer, question: Question, reached: Reached) -> Self {
        match answer {
            Answer::Yes => Self::Yes,
            Answer::Ask(_) => Self::Ask(vec![Asking { question, reached }]),
            Answer::No(key) => Self::No(key),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Removal {
    Yes,
    Ask(Vec<Asking>),
    Refused {
        others: Vec<SpaceId>,
        denied_by: PermissionKey,
    },
}

impl Stances {
    pub fn reads_worktree(&self, worktree: &AccessedWorktree) -> Decision {
        self.through(worktree, Question::Read, |_| true)
    }

    pub fn controls_worktree(&self, worktree: &AccessedWorktree) -> Decision {
        self.through(worktree, Question::Control, |accessor| {
            accessor.access == Access::Write
        })
    }

    pub fn gives_access(&self, worktree: &AccessedWorktree, giving: &Giving) -> Decision {
        let to = self.answer(Question::Control, giving.placement);
        let to = Decision::of(to, Question::Control, giving.to.clone().into());
        let needed = match (giving.access, giving.hold) {
            (Access::Read, false) => self.reads_worktree(worktree),
            (Access::Read, true) | (Access::Write, _) => self.controls_worktree(worktree),
        };
        to.and(needed)
    }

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
