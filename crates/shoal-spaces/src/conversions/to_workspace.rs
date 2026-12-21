//! A chat becoming a workspace, after which its agent restarts there when
//! its turn ends.
use crate::Spaces;
use crate::daemon::Daemon;
use shoal_ids::space_ids::SpaceId;
use std::{collections::BTreeMap, sync::Arc};

use anyhow::{Context as _, Result, ensure};

use super::Converting;
use crate::{
    model::{OpenedWorkspace, Space},
    protocol::{CreationOptions, operations::StartedWorkspace},
    {
        scope::Caller,
        starts::{Preparing, Recorded},
    },
};
use shoal_protocol::space_names::SpaceSelector;

/// A workspace on `branch`, which `issue` links when given, as `claim` says,
/// from `base` when the branch is new.
pub struct WorkspaceConversion {
    pub branch: String,
    pub issue: Option<crate::forge::items::reference::ItemInput>,
    pub claim: shoal_protocol::links::issue::Claim,
    pub base: Option<String>,
    pub options: CreationOptions,
}

impl Spaces {
    /// Starts preparing it in the caller's environment `env`. The agent
    /// restarts there in the mode it has, resuming its session, once its
    /// turn ends and the workspace is ready.
    pub async fn convert_to_workspace(
        &self,
        daemon: &Arc<dyn Daemon>,
        selector: &SpaceSelector,
        conversion: WorkspaceConversion,
        env: Option<BTreeMap<String, String>>,
        caller: &Caller,
    ) -> Result<StartedWorkspace> {
        let chat = self.convertible_chat(selector).await?;
        let repository = (chat.repository_id().cloned()).context("the chat has no repository")?;
        let settings = daemon
            .settings()
            .repository_settings_with_templates(&repository)
            .await?;
        // The chat's running agent carries on there in the mode it has.
        let mode = (chat.mode.clone()).unwrap_or_else(crate::model::chat_mode);
        self.ensure_local_mode(&settings, &mode)?;
        ensure!(
            chat.space_state.live(),
            "chat {} is stopped; resume it before giving it a worktree",
            chat.name
        );
        let converting = Converting { chat, mode };
        ensure!(
            !conversion.options.disposable,
            "a conversion keeps whether the space is disposable; leave out --disposable"
        );
        let warnings = match &conversion.issue {
            Some(input) => {
                let chat = &converting.chat;
                let issue = (input.clone(), conversion.claim);
                (self.take_on_issue(&**daemon, chat, &issue, caller)).await?
            }
            None => Vec::new(),
        };
        // Held until the preparation is recorded, which the relocation then
        // waits for.
        let making = self.make_converted(daemon, converting, conversion, env, caller);
        let mut started = self.conversion_handovers.hold(making).await?;
        started.warnings.extend(warnings);
        Ok(started)
    }

    /// Records the preparation the chat's agent waits for. Call once the
    /// hand-overs are held.
    async fn make_converted(
        &self,
        daemon: &Arc<dyn Daemon>,
        converting: Converting,
        conversion: WorkspaceConversion,
        env: Option<BTreeMap<String, String>>,
        caller: &Caller,
    ) -> Result<StartedWorkspace> {
        let WorkspaceConversion {
            branch,
            base,
            options,
            ..
        } = conversion;
        let workspace =
            (self.create_converted(&**daemon, converting, branch, base, options)).await?;
        let recorded = Recorded::from(OpenedWorkspace {
            workspace,
            reused: false,
        });
        let preparing = Preparing {
            issue: None,
            claim: Default::default(),
            pr: None,
            agent: None,
            waiting: None,
            queue_entry: None,
            blockers: Default::default(),
            unfollowed: false,
            env,
        };
        let started = self.begin_recorded(daemon, recorded, None, preparing, caller);
        let started = started.await?.into_workspace()?;
        // Its worktree exists, so nothing holds its preparation.
        let operation =
            (started.operation.clone()).context("the conversion's preparation waits")?;
        let id = started.workspace.id.clone();
        let follow_ups = (self.store)
            .write(move |tx| super::pending::record_preparation(tx, &id, &operation))
            .await?;
        // The relocation that wakes waits for the hand-overs this holds.
        self.follow_up(&**daemon, follow_ups).await?;
        Ok(started)
    }

    /// Refuses a workspace, and a chat that cannot become one wherever its
    /// agent stands.
    async fn convertible_chat(&self, selector: &SpaceSelector) -> Result<Space> {
        let chat = self.space(selector).await?;
        shoal_protocol::target_checks::Conversion::Workspace
            .judge(&chat)
            .require()?;
        ensure!(
            !self.space_removals.reserved(&chat.id),
            "chat {} is being removed",
            chat.name
        );
        Ok(chat)
    }

    /// Refuses while the space's agent has yet to restart after another
    /// conversion.
    pub(super) async fn ensure_not_converting(&self, id: &SpaceId, name: &str) -> Result<()> {
        shoal_protocol::target_checks::conversion::require_available(
            name,
            self.converting(id).await?,
        )
    }

    pub async fn converting(&self, id: &SpaceId) -> Result<bool> {
        let space = id.clone();
        let pending = self
            .store
            .read(move |db| super::pending(db.state(), &space))
            .await?;
        Ok(pending.is_some())
    }

    /// One that restarts it waits for its turn to end, or a relocation is
    /// moving it now.
    pub async fn moves_agent(&self, id: &SpaceId) -> Result<bool> {
        if self.relocating.contains(id) {
            return Ok(true);
        }
        let space = id.clone();
        let pending = self
            .store
            .read(move |db| super::pending(db.state(), &space))
            .await?;
        Ok(pending.is_some_and(|pending| pending.restarts_agent()))
    }
}

mod worktree;

#[cfg(test)]
mod tests;
