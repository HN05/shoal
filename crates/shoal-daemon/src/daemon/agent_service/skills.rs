//! The skills the AI tools read, which the skills subsystem installs.
use crate::daemon::Manager;
use futures_util::future::BoxFuture;
use shoal_agents::daemon::Skills;
use shoal_protocol::agent::Agent;

impl Skills for Manager {
    fn install_skills<'a>(&'a self, agent: &'a Agent) -> BoxFuture<'a, ()> {
        Box::pin(self.skills.install_for(agent))
    }
}
