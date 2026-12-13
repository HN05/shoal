//! The daemon's checks of a start as settling runs them: the launch they
//! take, and the existing workspace they find, whose stopped agent the
//! caller chooses to resume or replace.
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
    /// The existing workspace the start goes into, refusing what the launch
    /// refuses there. Its stopped or asleep agent the launch does not
    /// replace is the caller's to resume or replace, once nothing else
    /// refuses the replacing launch.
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

/// `launch` as its checks take it: without the parent settling took from a
/// scoped caller's own space, which they infer again where a new space needs
/// one, so it is no `--parent` that a start into an existing workspace
/// refuses.
pub(super) fn as_named(launch: &Launch, names_parent: bool) -> Launch {
    let parent = launch.parent.clone().filter(|_| names_parent);
    Launch {
        parent,
        ..launch.clone()
    }
}

/// Whether a caller that `prompts` chooses between resuming and replacing
/// the stopped agent that refused the launch with `error`.
fn asks_about_stopped(error: &anyhow::Error, prompts: bool) -> bool {
    prompts && crate::refusal::Reason::of(error) == Some(crate::refusal::Reason::StoppedAgent)
}

#[cfg(test)]
mod tests;
