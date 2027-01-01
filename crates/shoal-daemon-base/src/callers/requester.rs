use shoal_protocol::model::Actor;

use super::Caller;

pub trait Requester: Copy {
    fn takes_approvals(self) -> bool;

    fn output_reset_need(self) -> super::reach::Need {
        super::reach::Need::Control
    }

    fn needs_approval(self, required: bool) -> bool {
        required && self.takes_approvals()
    }

    fn actor(self) -> Actor;

    fn reads_every_space(self) -> bool;

    fn controls_every_space(self) -> bool;

    fn confirms_on_terminal(self) -> bool;

    fn restores_at_top_level(self) -> bool;

    fn interacts_as_user(self) -> bool;

    fn influences_reviewers(self) -> bool;

    fn vouches_for_reviews(self) -> bool;

    fn agrees_for_reviewers(self) -> bool;

    fn attaches_elsewhere(self) -> bool;

    fn changes_other_repositories(self) -> bool;

    fn acts_on_any_run(self) -> bool;

    fn clones_repositories(self) -> bool;

    fn manages_hub(self) -> bool;

    fn hands_on_retired_work(self) -> bool;

    fn gates_merge_at_request(self) -> bool;

    fn decides_as_agent(self) -> bool;

    fn resolves_any_thread(self) -> bool;

    fn outranks_asleep_agents(self) -> bool;

    fn decides_every_request(self) -> bool;

    fn changes_anything(self) -> bool;

    fn carries_token(self) -> bool;

    fn has_space_above(self) -> bool;

    fn registers_repositories(self) -> bool;

    fn starts_in_its_terminal(self) -> bool;

    fn finds_current_space_by_directory(self) -> bool;
}

impl Caller {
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
}

#[cfg(test)]
mod tests;
