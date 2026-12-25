use crate::follow_ups::{Call, FollowUps};
use anyhow::{Context as _, Result};

use crate::Agents;
use crate::daemon::Daemon;
use crate::forge::items::link::LinkKind;
use crate::forge::items::reference::ItemInput;
use crate::model::QueuedPlan;
use crate::model::Relation;
use crate::model::Workspace;
use shoal_daemon_base::callers::Caller;
use shoal_ids::queue_entry_ids::QueueEntryId;
use shoal_protocol::space_names::SpaceSelector;

impl Agents {
    pub async fn open_queued_start(
        &self,
        daemon: &dyn Daemon,
        id: &QueueEntryId,
        caller: &Caller,
    ) -> Result<QueuedPlan> {
        let queued = self.queued_plan(id).await?;
        let space = (queued.entry.space()).context("the starting launch names no space")?;
        if let Ok(workspace) = daemon.spaces().space_by_id(space).await?.into_workspace() {
            let pr = queued.start.pr.clone();
            self.open_admitted(daemon, id, &workspace, pr, caller)
                .await?;
        }
        Ok(queued)
    }

    /// Refuses a workspace that is no longer the launch's ready, verified
    /// worktree.
    async fn open_admitted(
        &self,
        daemon: &dyn Daemon,
        id: &QueueEntryId,
        workspace: &Workspace,
        pr: Option<ItemInput>,
        caller: &Caller,
    ) -> Result<()> {
        let selector = SpaceSelector::id(&workspace.id);
        let workspace = daemon
            .openings()
            .reopen_workspace(&selector)
            .await?
            .workspace;
        self.queue_attach(daemon, id, &selector).await?;
        self.follow_up(
            daemon,
            FollowUps::call(Call::Refresh(Box::new(workspace.clone()))),
        )
        .await;
        if let Some(pr) = pr {
            self.link_start_pr(daemon, workspace, &pr, caller).await;
        }
        Ok(())
    }

    /// A refusal leaves the start to go on without the PR.
    async fn link_start_pr(
        &self,
        daemon: &dyn Daemon,
        workspace: Workspace,
        pr: &ItemInput,
        caller: &Caller,
    ) {
        let selector = SpaceSelector::id(&workspace.id);
        let (kind, relation) = (LinkKind::Pr, Relation::Assigned);
        let linked = (daemon
            .links()
            .link_item(&selector, kind, pr, relation, caller))
        .await;
        let warnings = match linked {
            Ok(warnings) => warnings,
            Err(error) => {
                let pr = shoal_protocol::entities::item_text(kind, pr);
                vec![format!("cannot link {pr}: {error:#}")]
            }
        };
        self.follow_up(
            daemon,
            FollowUps::call(Call::StartWarnings(Box::new(workspace.into()), warnings)),
        )
        .await;
    }
}
