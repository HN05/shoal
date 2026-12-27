//! Shoal's skills for an agent that starts again in place, which a restore
//! or a wrapper's new registration does without a launch's.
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
    /// Install Shoal's skills for `agent` before it starts again in `home`
    /// with `environment`; the skill directory its tool reads there.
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

    /// Install Shoal's skills for the agent of execution `id`, if it runs
    /// one, before it resumes in the space `space_id`, as
    /// [`Self::install_restarted_skills`] does.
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

    /// Install Shoal's skills for `agent` before it starts again in the
    /// space `space_id`: in `launched`, the directory its tool read under
    /// this daemon's latest plan, whatever changed in the config since, else
    /// where a launch there reads them now.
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

    /// [`Self::install_skills_in`] for `agent` in the space `space_id`, with
    /// the environment a registration there gives its processes.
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

    /// `home` with the environment it gives its processes: its `[env]`
    /// with its ports and directories.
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
