use shoal_ids::space_ids::SpaceId;
use shoal_ids::worktree_ids::WorktreeId;
use shoal_protocol::approvals::Grant;
use shoal_protocol::config::permissions::{Acting, PermissionKey, Permissions};
use shoal_protocol::hub::routing::VouchedSpace;
pub use shoal_protocol::reach::Question;

mod needs;
pub mod worktrees;

pub use needs::{Need, Reach, Reading, Reason, Refusal, Target, Verdict};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stance {
    pub every_space: bool,
    pub key: Acting,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stances {
    pub read: Stance,
    pub control: Stance,
}

impl Stances {
    pub fn new(permissions: &Permissions, every_space: impl Fn(Question) -> bool) -> Self {
        let stance = |question: Question| Stance {
            every_space: every_space(question),
            key: permissions.acting(question.key()),
        };
        Self {
            read: stance(Question::Read),
            control: stance(Question::Control),
        }
    }

    pub fn vouched(vouched: &VouchedSpace) -> Self {
        Self::new(&vouched.permissions, |question| match question {
            Question::Read => vouched.reads_every_space,
            Question::Control => vouched.controls_every_space,
        })
    }

    pub fn proposes(&self, question: Question) -> bool {
        self.of(question).key == Acting::Propose
    }

    pub fn of(&self, question: Question) -> Stance {
        match question {
            Question::Read => self.read,
            Question::Control => self.control,
        }
    }

    pub fn answer(&self, question: Question, placement: Placement) -> Answer {
        let control = self.answer_one(Question::Control, placement);
        match question {
            Question::Control => control,
            Question::Read if control == Answer::Yes => Answer::Yes,
            Question::Read => self.answer_one(Question::Read, placement),
        }
    }

    fn answer_one(&self, question: Question, placement: Placement) -> Answer {
        let stance = self.of(question);
        if placement.within(question) || stance.every_space {
            return Answer::Yes;
        }
        match stance.key {
            Acting::Direct => Answer::Yes,
            Acting::Propose => Answer::Ask(question.key()),
            Acting::Deny => Answer::No(question.key()),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Placement {
    pub own_subtree: bool,
    pub read_granted: bool,
    pub control_granted: bool,
}

impl Placement {
    pub fn granted(granted: Option<&Grant>, covers: impl Fn(&[SpaceId]) -> bool) -> Self {
        let covered =
            |question: Question| granted.is_some_and(|grant| covers(grant.spaces(question)));
        Self {
            own_subtree: false,
            read_granted: covered(Question::Read),
            control_granted: covered(Question::Control),
        }
    }

    pub fn of_worktree(granted: Option<&Grant>, worktree: &WorktreeId) -> Self {
        let covered = |question: Question| {
            granted.is_some_and(|grant| grant.worktrees(question).contains(worktree))
        };
        Self {
            own_subtree: false,
            read_granted: covered(Question::Read),
            control_granted: covered(Question::Control),
        }
    }

    pub fn of_root(granted: Option<&Grant>) -> Self {
        let root = SpaceId::root();
        Self::granted(granted, |spaces| spaces.contains(&root))
    }

    pub fn within(self, question: Question) -> bool {
        let granted = match question {
            Question::Read => self.read_granted || self.control_granted,
            Question::Control => self.control_granted,
        };
        self.own_subtree || granted
    }

    pub fn or(self, other: Self) -> Self {
        Self {
            own_subtree: self.own_subtree || other.own_subtree,
            read_granted: self.read_granted || other.read_granted,
            control_granted: self.control_granted || other.control_granted,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    Yes,
    Ask(PermissionKey),
    No(PermissionKey),
}

pub fn denied_by(key: PermissionKey, refused: &str) -> String {
    format!("{refused}; this space's {key} permission is \"deny\"")
}

#[cfg(test)]
mod tests;
