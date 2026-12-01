//! The questions the daemon asks of a request's sender, whose answers decide
//! what the request may do and how. Each states its rule once, so no site
//! rebuilds it from whether a caller is present.
use shoal_protocol::model::Actor;

use super::Caller;

/// The sender of a request, a scoped caller or the user at space 0, as the questions
/// that decide its request see it.
pub trait Requester: Copy {
    /// Whether a configured approval holds its requests: a scoped caller's
    /// wait for one, and the user's never do.
    fn takes_approvals(self) -> bool;

    /// Whether its request for a lease whose setting `required` says it
    /// needs approval waits for one.
    fn needs_approval(self, required: bool) -> bool {
        required && self.takes_approvals()
    }

    /// Who it acts for, and so whose forge account it acts as: an agent
    /// for a scoped caller, else the user.
    fn actor(self) -> Actor;

    /// Whether its scope reaches every space whatever space it acts for:
    /// the user's does. A scoped caller's reaches what its space reaches,
    /// which takes the daemon's state to tell.
    fn reaches_every_space(self) -> bool;

    /// Whether the terminal that runs its command confirms what the command
    /// does, as the user's does. An agent's command asks the user through
    /// an approval request instead.
    fn confirms_on_terminal(self) -> bool;

    /// Whether its removal of a space goes ahead whatever holds the space,
    /// as the user's does. A scoped caller's releases only the user's
    /// holds, as its `user_holds` permission allows.
    fn removes_over_holds(self) -> bool;

    /// Whether a restore it asks for opens the space at the top level when
    /// the space's parent cannot take it, as the user's does. A scoped
    /// caller's is refused, since its scope ends below that parent.
    fn restores_at_top_level(self) -> bool;

    /// Whether what it sends an agent counts as the user's interaction
    /// with that agent: the user's does, and a scoped caller's, such as a
    /// coordinator's, does not.
    fn interacts_as_user(self) -> bool;

    /// Whether its terminal attaches to an agent that runs on another
    /// machine, which lets placement start its `--here` launch there: the
    /// user's does, and a space's process cannot.
    fn attaches_elsewhere(self) -> bool;

    /// Whether it changes issues, PRs and CI runs in repositories other
    /// than its space's own, as the user does. An agent only reads them.
    fn changes_other_repositories(self) -> bool;

    /// Whether its merge of a PR passes the merge's review gate when the
    /// daemon receives the request, as the user's does. A scoped caller's
    /// passes it in its scope, before its permission.
    fn gates_merge_at_request(self) -> bool;

    /// Whether its decisions on an item, such as a merge or a verdict, are
    /// the agent's own posts, which the agent's watches leave out: a scoped
    /// caller's are, and the user's reach the agent.
    fn decides_as_agent(self) -> bool;

    /// Whether it resolves a thread from either side, as the user does. A
    /// scoped caller resolves one only from the side that resolves it.
    fn resolves_any_thread(self) -> bool;

    /// Whether every asleep agent yields its leases to its busy request, as
    /// each does to the user's. A scoped caller's takes only from those
    /// whose space's priority is no higher than its own's.
    fn outranks_asleep_agents(self) -> bool;
}

impl Requester for &Caller {
    fn takes_approvals(self) -> bool {
        !self.space_id.is_root()
    }

    fn actor(self) -> Actor {
        match self.space_id.is_root() {
            true => Actor::User,
            false => Actor::Agent,
        }
    }

    fn reaches_every_space(self) -> bool {
        self.space_id.is_root()
    }

    fn confirms_on_terminal(self) -> bool {
        self.space_id.is_root()
    }

    fn removes_over_holds(self) -> bool {
        self.space_id.is_root()
    }

    fn restores_at_top_level(self) -> bool {
        self.space_id.is_root()
    }

    fn interacts_as_user(self) -> bool {
        self.space_id.is_root()
    }

    fn attaches_elsewhere(self) -> bool {
        self.space_id.is_root()
    }

    fn changes_other_repositories(self) -> bool {
        self.space_id.is_root()
    }

    fn gates_merge_at_request(self) -> bool {
        self.space_id.is_root()
    }

    fn decides_as_agent(self) -> bool {
        !self.space_id.is_root()
    }

    fn resolves_any_thread(self) -> bool {
        self.space_id.is_root()
    }

    fn outranks_asleep_agents(self) -> bool {
        self.space_id.is_root()
    }
}

#[cfg(test)]
mod tests;
