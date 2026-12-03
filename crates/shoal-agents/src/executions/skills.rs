//! Shoal's skills for an agent that starts again in place, which a restore
//! or a wrapper's new registration does without a launch's.
use std::{collections::BTreeMap, ffi::OsString};

use shoal_ids::{execution_ids::ExecutionId, space_ids::SpaceId};

use super::{ProcessDirectories, homes::Home};
use crate::Agents;
use crate::daemon::Daemon;
use crate::log;
use crate::model::PortReservation;

impl Agents {
    /// Install Shoal's skills for the agent of execution `id`, if it runs
    /// one, before it starts again in `home` with `environment`.
    pub(crate) async fn install_skills_in(
        &self,
        daemon: &dyn Daemon,
        id: &ExecutionId,
        home: &Home,
        environment: &BTreeMap<String, OsString>,
    ) {
        if let Some(agent) = self.agent_name(id).await {
            let skills = daemon.skills();
            (skills.install_skills(&agent, home.settings(), environment)).await;
        }
    }

    /// [`Self::install_skills_in`] for the agent of execution `id` that
    /// resumes in the space `space_id` with `ports`.
    pub(crate) async fn install_resumed_skills(
        &self,
        daemon: &dyn Daemon,
        id: &ExecutionId,
        space_id: &SpaceId,
        ports: &[PortReservation],
    ) {
        match self.execution_home(daemon, space_id).await {
            Ok(home) => {
                let environment = home.environment(ports, &ProcessDirectories::none());
                self.install_skills_in(daemon, id, &home, &environment)
                    .await;
            }
            Err(error) => log!("skills for execution {id}: {error:#}"),
        }
    }
}
