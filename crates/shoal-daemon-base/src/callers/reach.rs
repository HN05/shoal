//! Every answer here is decided from the values passed in, without the
//! daemon's state.
use shoal_ids::space_ids::SpaceId;
use shoal_ids::worktree_ids::WorktreeId;
use shoal_protocol::approvals::Grant;
use shoal_protocol::config::permissions::{Acting, PermissionKey, Permissions};
use shoal_protocol::hub::routing::VouchedSpace;
pub use shoal_protocol::reach::Question;

pub mod worktrees;

/// What a caller holds toward one question, whatever space it names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stance {
    /// Whether it answers yes for every space, as the root does, or as the
    /// machine that vouches for it says.
    pub every_space: bool,
    /// The value of the question's permission.
    pub key: Acting,
}

/// What a caller holds toward both questions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stances {
    pub read: Stance,
    pub control: Stance,
}

impl Stances {
    /// The stances of a caller whose space holds `permissions`, which
    /// `every_space` answers yes for every space or not, question by
    /// question.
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

    /// The stances of a space's process that another machine vouches for,
    /// with the answers that machine gives.
    pub fn vouched(vouched: &VouchedSpace) -> Self {
        Self::new(&vouched.permissions, |question| match question {
            Question::Read => vouched.reads_every_space,
            Question::Control => vouched.controls_every_space,
        })
    }

    /// Whether a command may ask to take a space outside the caller's
    /// subtree for `question`.
    pub fn proposes(&self, question: Question) -> bool {
        self.of(question).key == Acting::Propose
    }

    /// What the caller holds toward `question`.
    pub fn of(&self, question: Question) -> Stance {
        match question {
            Question::Read => self.read,
            Question::Control => self.control,
        }
    }

    /// The answer to `question` for a space that lies as `placement` says.
    /// A caller that controls a space reads it.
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
            Acting::Deny => Answer::No,
        }
    }
}

/// What a request needs of the space it targets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Need {
    /// It changes the space, which its caller controls.
    Control,
    /// It only reads the space, as one its caller controls or one whose
    /// worktree the caller's space reads.
    ReadsControlled,
    /// It only reads the space, which its caller reads, or whose worktree
    /// the caller's space reads.
    Read,
}

impl Need {
    /// What a request that asks `question` of its target needs, where it
    /// `reads` only, never changing the space.
    pub fn of(question: Question, reads: bool) -> Self {
        match (question, reads) {
            (Question::Read, _) => Self::Read,
            (Question::Control, true) => Self::ReadsControlled,
            (Question::Control, false) => Self::Control,
        }
    }

    /// The question its caller must answer yes to for the space.
    pub fn question(self) -> Question {
        match self {
            Self::Read => Question::Read,
            Self::Control | Self::ReadsControlled => Question::Control,
        }
    }

    /// Whether it only reads the space, which a space whose worktree the
    /// caller's space reads also allows.
    pub fn reads(self) -> bool {
        match self {
            Self::Read | Self::ReadsControlled => true,
            Self::Control => false,
        }
    }
}

/// Where the space a question names lies for a caller.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Placement {
    /// In the caller's own subtree.
    pub own_subtree: bool,
    /// In the subtree of a space an approval of its command lets it read.
    pub read_granted: bool,
    /// In the subtree of a space an approval of its command lets it
    /// control.
    pub control_granted: bool,
}

impl Placement {
    /// The placement of a space outside the caller's subtree, which
    /// `granted` lets its command take for each question whose list of
    /// spaces `covers` the space.
    pub fn granted(granted: Option<&Grant>, covers: impl Fn(&[SpaceId]) -> bool) -> Self {
        let covered =
            |question: Question| granted.is_some_and(|grant| covers(grant.spaces(question)));
        Self {
            own_subtree: false,
            read_granted: covered(Question::Read),
            control_granted: covered(Question::Control),
        }
    }

    /// The placement of the worktree `worktree`, which lies in no subtree,
    /// for a caller whose command `granted` lets take it by its ID.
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

    /// The placement of space 0, whose subtree is every space, for a caller
    /// whose command `granted` lets take spaces.
    pub fn of_root(granted: Option<&Grant>) -> Self {
        let root = SpaceId::root();
        Self::granted(granted, |spaces| spaces.contains(&root))
    }

    /// Whether the space lies where the caller answers yes to `question`
    /// whatever it holds: in its own subtree, or below a space an approval
    /// lets its command take for the question, or control, which reading
    /// follows.
    pub fn within(self, question: Question) -> bool {
        let granted = match question {
            Question::Read => self.read_granted || self.control_granted,
            Question::Control => self.control_granted,
        };
        self.own_subtree || granted
    }

    /// This placement, or `other`'s where it is in a place this one is
    /// not.
    pub fn or(self, other: Self) -> Self {
        Self {
            own_subtree: self.own_subtree || other.own_subtree,
            read_granted: self.read_granted || other.read_granted,
            control_granted: self.control_granted || other.control_granted,
        }
    }
}

/// The answer to a question about a caller and a space.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    Yes,
    /// Not until an approval under the permission `key`, which binds the
    /// caller's command and the space, lets its command take it.
    Ask(PermissionKey),
    No,
}

#[cfg(test)]
mod tests;
