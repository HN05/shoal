//! The skills the AI tools read, which the skills subsystem installs.
use std::{collections::BTreeMap, ffi::OsString};

use crate::daemon::Manager;
use futures_util::future::BoxFuture;
use shoal_agents::daemon::Skills;
use shoal_core::{ai::SkillDirectory, config::Effective};
use shoal_protocol::agent::Agent;

impl Skills for Manager {
    fn install_skills<'a>(
        &'a self,
        agent: &'a Agent,
        settings: &'a Effective,
        environment: &'a BTreeMap<String, OsString>,
    ) -> BoxFuture<'a, Option<SkillDirectory>> {
        Box::pin(self.skills.install_for(agent, settings, environment))
    }

    fn install_skills_in<'a>(
        &'a self,
        agent: &'a Agent,
        directory: &'a SkillDirectory,
    ) -> BoxFuture<'a, ()> {
        Box::pin(self.skills.install_in(agent, directory.clone()))
    }
}
