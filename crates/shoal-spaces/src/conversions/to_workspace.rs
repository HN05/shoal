//! A chat becoming a workspace, after which its agent restarts there when
//! its turn ends.
use crate::Spaces;
use crate::daemon::Daemon;
use crate::daemon::OpenIssue;
use crate::forge::items::reference::ItemInput;
use shoal_ids::space_ids::SpaceId;
use std::{collections::BTreeMap, sync::Arc};

use anyhow::{Context as _, Result, bail, ensure};

use super::{Carrying, Converting, to_agent::switching};
use crate::{
    config::modes::ModeName,
    model::{ModeSpace, OpenedWorkspace, Space},
    protocol::{AgentChange, CreationOptions, operations::StartedWorkspace},
    {
        scope::Caller,
        starts::{Preparing, Recorded},
    },
};
use shoal_protocol::space_names::SpaceSelector;

/// A workspace on `branch`, which `issue` links when given, as `claim` says,
/// from `base` when the branch is new, with its agent in `mode`, carrying on
/// as `agent` asks.
pub struct WorkspaceConversion {
    pub branch: String,
    pub issue: Option<crate::forge::items::reference::ItemInput>,
    pub claim: shoal_protocol::links::issue::Claim,
    pub base: Option<String>,
    pub options: CreationOptions,
    pub mode: ModeName,
    pub agent: AgentChange,
}

impl Spaces {
    /// Starts preparing it in the caller's environment `env`. The agent
    /// restarts there, resuming its session, once its turn ends and the
    /// workspace is ready, or another agent tool takes its work over then,
    /// also from a stopped agent.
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
        crate::config::modes::ensure_startable_in(&settings.modes, &conversion.mode)?;
        ensure!(
            !conversion.options.disposable,
            "a conversion keeps whether the space is disposable; leave out --disposable"
        );
        let converting = self.converting_chat(&**daemon, chat, &settings, &conversion, caller);
        let converting = converting.await?;
        let warnings = match &conversion.issue {
            Some(input) => {
                let chat = &converting.chat;
                let issue = (input, conversion.claim);
                (self.link_converted_issue(&**daemon, chat, issue, caller)).await?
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

    /// The running agent carries on there with the permissions `conversion`
    /// gives it, or another agent tool takes the work over, also from a
    /// stopped agent.
    async fn converting_chat(
        &self,
        daemon: &dyn Daemon,
        chat: Space,
        settings: &crate::config::Effective,
        conversion: &WorkspaceConversion,
        caller: &Caller,
    ) -> Result<Converting> {
        let current = self.agent_of(&chat.id).await?;
        let place = (settings, ModeSpace::WORKSPACE, self.config.inherited());
        let (mode, change) = (&conversion.mode, &conversion.agent);
        let taking = switching(chat.narrowing, place, mode, change, current.as_ref())?;
        ensure!(
            chat.space_state.live() || taking.is_some(),
            "chat {} is stopped; restore it before converting it, or hand its work to another agent tool with --agent",
            chat.name
        );
        let carried = (taking.as_ref(), change);
        (self.ensure_carrying_held(daemon, &chat.id, carried, caller)).await?;
        if !chat.space_state.live() {
            // Not an agent that waits in the agent queue, which the handoff
            // could not replace once the chat is a workspace.
            let space = self.space(&SpaceSelector::id(&chat.id)).await?;
            daemon.agents().ensure_replaceable(&space).await?;
        }
        let narrowing = change.permissions.applied_to(chat.narrowing);
        Ok(Converting {
            chat: Space { narrowing, ..chat },
            mode: mode.clone(),
            carrying: Carrying {
                model: change.model.clone(),
                taking: taking.map(Box::new),
            },
        })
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
            blockers: Vec::new(),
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
        let chat = match self.space(selector).await?.into_workspace() {
            Err(chat) => chat,
            Ok(workspace) => {
                bail!("{} is a workspace already", workspace.name)
            }
        };
        self.ensure_not_converting(&chat.id, &chat.name).await?;
        if let Some(workspace) = chat.workdir.workspace() {
            bail!(
                "chat {} runs in the worktree of {}, which stays that workspace's; start a chat in the checkout to convert",
                chat.name,
                workspace.name
            );
        }
        ensure!(
            chat.repository_id().is_some(),
            "chat {} has no repository to make a workspace in",
            chat.name
        );
        ensure!(
            !self.space_removals.reserved(&chat.id),
            "chat {} is being removed",
            chat.name
        );
        Ok(chat)
    }

    /// The workspace it becomes keeps the issue, which it takes on as
    /// `claim` says. Assigns as `caller`'s account on the forge and returns
    /// what that warns of.
    async fn link_converted_issue(
        &self,
        daemon: &dyn Daemon,
        chat: &Space,
        (input, claim): (&ItemInput, shoal_protocol::links::issue::Claim),
        caller: &Caller,
    ) -> Result<Vec<String>> {
        let checkout = self.chat_checkout_path(daemon, chat).await?;
        let OpenIssue { url, title, .. } = daemon.items().read_open_issue(&checkout, input).await?;
        let selector = SpaceSelector::id(&chat.id);
        (daemon
            .links()
            .set_issue(&selector, &url.into(), (Some(title), claim), caller))
        .await
    }

    /// Refuses while the space's agent has yet to restart after another
    /// conversion.
    pub(super) async fn ensure_not_converting(&self, id: &SpaceId, name: &str) -> Result<()> {
        ensure!(
            !self.converting(id).await?,
            "{name} is converting already; its agent restarts in the new place once its turn ends"
        );
        Ok(())
    }

    pub async fn converting(&self, id: &SpaceId) -> Result<bool> {
        let space = id.clone();
        let pending = self
            .store
            .read(move |db| super::pending(db, &space))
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
            .read(move |db| super::pending(db, &space))
            .await?;
        Ok(pending.is_some_and(|pending| pending.restarts_agent()))
    }
}

mod worktree;

#[cfg(test)]
mod tests;
