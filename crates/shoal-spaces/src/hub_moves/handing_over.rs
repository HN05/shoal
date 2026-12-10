//! The start a package of a space places it by when the hub continues the
//! space on another machine, as when its own shuts down or sleeps.
use crate::Spaces;
use crate::daemon::Daemon;
use anyhow::Result;
use shoal_ids::member_ids::MemberId;
use shoal_protocol::placement::snapshot::{AgentStart, Fit, Request};

use crate::{
    config::modes::{self, ModeName},
    launches::lifetime,
    model::{RemovedSpace, Space},
};

impl Spaces {
    /// The origin of its repository, the tool of the launch it carries, else
    /// of the agent that continues there, else each machine's default one,
    /// the mode whose definition the launch's mode, else its own, takes,
    /// which a setup's is, and its lifetime. Its mode must
    /// start a space in its repository or without one as it is, which it
    /// keeps. Whether it has a worktree may differ from what its mode
    /// starts, as for a start without a branch in `worker`, so either
    /// fits.
    pub async fn package_start(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
        packaged: &RemovedSpace,
    ) -> Result<Request> {
        let origin = self.handover_origin(daemon, space).await?;
        let stopped = packaged.agents.iter().map(|agent| &agent.record.agent);
        let last = packaged.last_sessions.iter().map(|last| &last.agent);
        // The launch is what starts, whatever sessions its space kept.
        let launching = packaged.launch.iter().map(|kept| &kept.start.launch.agent);
        let agent = launching.chain(stopped).chain(last).next();
        let launched = (packaged.launch.as_ref()).and_then(|kept| kept.start.launch.mode.clone());
        let mode = (launched.or_else(|| space.mode.clone())).unwrap_or(ModeName::DEFAULT);
        let mode = modes::defining(&mode, space.mode_space())?;
        Ok(Request {
            skipped: Vec::new(),
            origin_elsewhere: false,
            caller_only: Vec::new(),
            origin,
            base: None,
            agent: Some(AgentStart {
                agent: agent.map(|agent| agent.name().to_owned()),
                mode: Some(mode.to_string()),
                fit: Fit {
                    worktree: None,
                    branch: None,
                    repository: Some(space.repository_id().is_some()),
                },
                ..AgentStart::default()
            }),
            lifetime: lifetime(space.disposable),
            // The hub, which places it, names its caller.
            caller: MemberId::from(String::new()),
            parent: None,
        })
    }

    /// By the key machines match repositories by: none for a space without
    /// one.
    async fn handover_origin(&self, daemon: &dyn Daemon, space: &Space) -> Result<Option<String>> {
        let Some(id) = space.repository_id() else {
            return Ok(None);
        };
        let repository = daemon
            .repositories()
            .repository(crate::repository::Selector::from(id))
            .await?;
        let url = shoal_git::origins().source_url(&repository.source).await?;
        Ok(url.map(|url| shoal_protocol::repository::url_key(&url)))
    }
}

#[cfg(test)]
mod tests;
