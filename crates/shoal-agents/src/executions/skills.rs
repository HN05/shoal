use std::{collections::BTreeMap, ffi::OsString};

use anyhow::Result;
use shoal_core::ai::SkillDirectory;
use shoal_ids::{execution_ids::ExecutionId, space_ids::SpaceId};

use super::homes::Home;
use crate::Agents;
use crate::agent::Agent;
use crate::daemon::Daemon;
use crate::fsutil::off_runtime;
use crate::log;

impl Agents {
    pub(crate) async fn install_skills_in(
        &self,
        daemon: &dyn Daemon,
        agent: &Agent,
        home: &Home,
        environment: &BTreeMap<String, OsString>,
    ) -> Option<SkillDirectory> {
        let skills = daemon.skills();
        (skills.install_skills(agent, home.settings(), environment)).await
    }

    pub(crate) async fn install_resumed_skills(
        &self,
        daemon: &dyn Daemon,
        id: &ExecutionId,
        space_id: &SpaceId,
        launched: Option<&SkillDirectory>,
    ) {
        if let Some(agent) = self.agent_name(id).await {
            (self.install_restarted_skills(daemon, &agent, space_id, launched)).await;
        }
    }

    /// Uses `launched`, the directory the agent's tool read under this daemon's
    /// latest plan, whatever changed in the config since.
    async fn install_restarted_skills(
        &self,
        daemon: &dyn Daemon,
        agent: &Agent,
        space_id: &SpaceId,
        launched: Option<&SkillDirectory>,
    ) {
        match launched {
            Some(directory) => daemon.skills().install_skills_in(agent, directory).await,
            None => self.install_space_skills(daemon, agent, space_id).await,
        }
    }

    async fn install_space_skills(&self, daemon: &dyn Daemon, agent: &Agent, space_id: &SpaceId) {
        let started = async {
            let home = self.execution_home(daemon, space_id).await?;
            self.process_environment(home).await
        };
        match started.await {
            Ok((home, environment)) => {
                (self.install_skills_in(daemon, agent, &home, &environment)).await;
            }
            Err(error) => log!("skills for {agent} in space {space_id}: {error:#}"),
        }
    }

    async fn process_environment(&self, home: Home) -> Result<(Home, BTreeMap<String, OsString>)> {
        let caches = home.caches();
        let (state, records) = (self.store.state(), self.records.clone());
        let (home, provisions) = off_runtime::run(move || {
            let provisions = home.provide(&state, &*records, (&caches, None))?;
            Ok((home, provisions))
        })
        .await?;
        let environment = home.environment(&provisions.ports, &provisions.directories);
        Ok((home, environment))
    }
}

#[cfg(test)]
mod tests;
