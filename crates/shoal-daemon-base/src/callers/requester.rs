//! The questions the daemon asks of a request's sender, whose answers decide
//! what the request may do and how. Each states its rule once, so no site
//! rebuilds it from whether the caller is the root.
use shoal_protocol::model::Actor;

use super::Caller;

/// The sender of a request, a space's process or the root at space 0, as
/// the questions that decide its request see it.
pub trait Requester: Copy {
    /// Whether a configured approval holds its requests: a scoped caller's
    /// wait for one, and the user's never do.
    fn takes_approvals(self) -> bool;

    /// What resetting the outputs of a space needs of it.
    fn output_reset_need(self) -> super::reach::Need {
        super::reach::Need::Control
    }

    /// Whether its request for a lease whose setting `required` says it
    /// needs approval waits for one.
    fn needs_approval(self, required: bool) -> bool {
        required && self.takes_approvals()
    }

    /// Who it acts for, and so whose forge account it acts as: an agent
    /// for a scoped caller, else the user.
    fn actor(self) -> Actor;

    /// Whether it reads every space whatever space it acts for: the
    /// user's does. A scoped caller reads what its space and its
    /// `read_any_space` permission let it, which takes the daemon's state to
    /// tell.
    fn reads_every_space(self) -> bool;

    /// Whether it controls every space whatever space it acts for: the
    /// user's does. A scoped caller controls what its space and its
    /// `control_any_space` permission let it, which takes the daemon's
    /// state to tell.
    fn controls_every_space(self) -> bool;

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

    /// Whether what it sends or does to a reviewer's agent influences the
    /// reviews that reviewer writes: a scoped caller's does, and the
    /// user's does not.
    fn influences_reviewers(self) -> bool;

    /// Whether it vouches for a review a reviewer wrote though someone
    /// influenced the reviewer: the user does, and no space's process,
    /// since the review then attests the influencer's work.
    fn vouches_for_reviews(self) -> bool;

    /// Whether its settling of a reviewer's blocker needs nobody's
    /// agreement, and its answer to a holder's proposed outcome agrees or
    /// disagrees for the reviewer: the user's do, and a space's process's
    /// do not.
    fn agrees_for_reviewers(self) -> bool;

    /// Whether its terminal attaches to an agent that runs on another
    /// machine, which lets placement start its `--here` launch there: the
    /// user's does, and a space's process cannot.
    fn attaches_elsewhere(self) -> bool;

    /// Whether it changes issues, PRs and CI runs in repositories other
    /// than its space's own, as the user does. An agent only reads them.
    fn changes_other_repositories(self) -> bool;

    /// Whether it acts on any CI run, whatever its branch and repository,
    /// as the root does. A scoped caller acts on the runs of the default
    /// branch and of the branches of the workspaces its scope reaches.
    fn acts_on_any_run(self) -> bool;

    /// Whether its import of a space registers the repository it lacks by
    /// cloning it, as the root's does. A scoped caller imports only into a
    /// registered repository its own space allows.
    fn clones_repositories(self) -> bool;

    /// Whether it manages the hub's machines, pairing, joining, leaving,
    /// revoking and renaming them, and serves placement for the hub, as the
    /// root does. No space's process does.
    fn manages_hub(self) -> bool;

    /// Whether it reads the store's change log, which holds every space's
    /// records and history unsorted by scope, as the root does. No space's
    /// process does.
    fn reads_change_log(self) -> bool;

    /// Whether it hands this machine the work another machine's retired
    /// copy of a space held, which this machine keeps as a checkpoint of
    /// the space, as that machine's daemon does as the root. No space's
    /// process does.
    fn hands_on_retired_work(self) -> bool;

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

    /// Whether it decides every approval request, whatever space made it
    /// and whether that space remains, as the root, at whom every
    /// escalation ends, does. A scoped caller decides those that reach it.
    fn decides_every_request(self) -> bool;

    /// Whether it may change what its scope reaches, deciding a request
    /// among it. A read-only caller, such as the gate's run, only reads.
    fn changes_anything(self) -> bool;

    /// Whether the processes that act for it carry a scope token, by which
    /// the daemon tells them: a space's do, and the root's send none.
    fn carries_token(self) -> bool;

    /// Whether its space has a space above it, which what it sends up
    /// reaches: every space's does but space 0's, the root's.
    fn has_space_above(self) -> bool;

    /// Whether its terminal registers a repository its start names that
    /// none registered is, as the user's does. An agent leaves registering
    /// to the user.
    fn registers_repositories(self) -> bool;

    /// Whether the terminal that runs its command keeps the agents it
    /// starts: places them beside it, runs one that runs its own way, and
    /// starts one the user waits for past the queue, as the user's does. A
    /// space's process leaves its starts to the queue.
    fn starts_in_its_terminal(self) -> bool;

    /// Whether its current space, which `.` and `s.` name, is the
    /// workspace whose worktree holds its working directory, as the user's
    /// is. A scoped caller's is its own space, whatever its directory.
    fn finds_current_space_by_directory(self) -> bool;

    /// Whether a restore it asks for starts ahead of the builds that wait
    /// for memory, as the user's does, since the user waits for it. A
    /// scoped caller's waits behind them as a launch does.
    fn restores_past_waiting_builds(self) -> bool;
}

impl Caller {
    /// Whether it is the root, the caller at space 0, which answers each
    /// question as the user's own process.
    fn is_root(&self) -> bool {
        self.space_id.is_root()
    }
}

impl Requester for &Caller {
    fn takes_approvals(self) -> bool {
        !self.is_root()
    }

    fn finds_current_space_by_directory(self) -> bool {
        self.is_root()
    }

    fn actor(self) -> Actor {
        match self.is_root() {
            true => Actor::User,
            false => Actor::Agent,
        }
    }

    fn reads_every_space(self) -> bool {
        self.is_root()
    }

    fn controls_every_space(self) -> bool {
        self.is_root()
    }

    fn confirms_on_terminal(self) -> bool {
        self.is_root()
    }

    fn removes_over_holds(self) -> bool {
        self.is_root()
    }

    fn restores_at_top_level(self) -> bool {
        self.is_root()
    }

    fn interacts_as_user(self) -> bool {
        self.is_root()
    }

    fn influences_reviewers(self) -> bool {
        !self.is_root()
    }

    fn vouches_for_reviews(self) -> bool {
        self.is_root()
    }

    fn agrees_for_reviewers(self) -> bool {
        self.is_root()
    }

    fn attaches_elsewhere(self) -> bool {
        self.is_root()
    }

    fn changes_other_repositories(self) -> bool {
        self.is_root()
    }

    fn acts_on_any_run(self) -> bool {
        self.is_root()
    }

    fn clones_repositories(self) -> bool {
        self.is_root()
    }

    fn manages_hub(self) -> bool {
        self.is_root()
    }

    fn reads_change_log(self) -> bool {
        self.is_root()
    }

    fn hands_on_retired_work(self) -> bool {
        self.is_root()
    }

    fn gates_merge_at_request(self) -> bool {
        self.is_root()
    }

    fn decides_as_agent(self) -> bool {
        !self.is_root()
    }

    fn resolves_any_thread(self) -> bool {
        self.is_root()
    }

    fn outranks_asleep_agents(self) -> bool {
        self.is_root()
    }

    fn decides_every_request(self) -> bool {
        self.is_root()
    }

    fn changes_anything(self) -> bool {
        self.access == super::Access::Full
    }

    fn carries_token(self) -> bool {
        !self.is_root()
    }

    fn has_space_above(self) -> bool {
        !self.is_root()
    }

    fn registers_repositories(self) -> bool {
        self.is_root()
    }

    fn starts_in_its_terminal(self) -> bool {
        self.is_root()
    }

    fn restores_past_waiting_builds(self) -> bool {
        self.is_root()
    }
}

#[cfg(test)]
mod tests;
