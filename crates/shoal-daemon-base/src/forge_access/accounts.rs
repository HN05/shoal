use shoal_core::config::forges::{Forges, Whose};
use shoal_forge::transport::account::Account;

use super::ForgeAccess;
use crate::model::Actor;

fn user_identity(forges: &Forges) -> String {
    format!("user {}", forges.identity(Whose::User))
}

impl ForgeAccess {
    pub fn user_account(&self) -> Account {
        let forges = &self.config.current().machine.forges;
        let values = self.config.values();
        Account::user(forges.logins(Whose::User, values), self.http.clone())
            .remembering(self.memories.of(&user_identity(forges)))
            .naming_missing(Whose::User.missing())
    }

    pub fn agent_account(&self) -> Account {
        let forges = &self.config.current().machine.forges;
        let values = self.config.values();
        let tokens = forges.identity(Whose::Agent);
        let user = user_identity(forges);
        let identity = if tokens.is_empty() {
            user
        } else {
            format!("agent {tokens} {user}")
        };
        Account::agent(
            forges.logins(Whose::Agent, values),
            forges.logins(Whose::User, values),
            self.http.clone(),
        )
        .remembering(self.memories.of(&identity))
        .naming_missing(Whose::Agent.missing())
    }

    pub fn review_account(&self) -> Account {
        let forges = &self.config.current().machine.forges;
        let identity = format!("review {}", forges.identity(Whose::Review));
        let logins = forges.logins(Whose::Review, self.config.values());
        Account::user(logins, self.http.clone())
            .remembering(self.memories.of(&identity))
            .naming_missing(Whose::Review.missing())
    }

    pub fn account(&self, actor: Actor) -> Account {
        match actor {
            Actor::Agent => self.agent_account(),
            Actor::User => self.user_account(),
        }
    }
}
