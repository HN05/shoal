use crate::Spaces;
use crate::daemon::Daemon;
use anyhow::{Context as _, Result};
use shoal_protocol::launches::{
    Launch,
    settling::{OpenChoice, Starts},
};

use super::{Round, step::Step};
use crate::model::Workspace;

impl Spaces {
    pub(super) async fn checked(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        round: &Round<'_>,
    ) -> Result<Step<Option<Workspace>>> {
        let launch = &as_named(launch, round.names_parent);
        let error = match self
            .check_starting(daemon, launch.clone(), Starts::Agent, round.caller)
            .await
        {
            Ok(workspace) => return Ok(Step::Settled(workspace)),
            Err(error) => error,
        };
        if !asks_about_stopped(&error, round.asks.prompts) {
            return Err(error);
        }
        let replacing = Launch {
            replace: true,
            ..launch.clone()
        };
        let workspace = (self
            .check_starting(daemon, replacing, Starts::Agent, round.caller)
            .await?)
            .context("the start goes into no existing workspace")?;
        Ok(Step::Open(OpenChoice::StoppedAgent {
            id: workspace.id,
            number: workspace.number,
        }))
    }
}

/// The checks infer the parent settling took from a scoped caller's own space
/// again where a new space needs one, so it is no `--parent` that a start into
/// an existing workspace refuses.
pub(super) fn as_named(launch: &Launch, names_parent: bool) -> Launch {
    let parent = launch.parent.clone().filter(|_| names_parent);
    Launch {
        parent,
        ..launch.clone()
    }
}

fn asks_about_stopped(error: &anyhow::Error, prompts: bool) -> bool {
    prompts && crate::refusal::Reason::of(error) == Some(crate::refusal::Reason::StoppedAgent)
}

#[cfg(test)]
mod tests;
