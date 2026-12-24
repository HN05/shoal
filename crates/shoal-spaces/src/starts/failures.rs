use crate::Spaces;
use crate::daemon::Daemon;
use shoal_selectors::Selector;
use std::sync::Arc;

use shoal_ids::space_ids::SpaceId;
use shoal_ids::worktree_ids::WorktreeId;
use shoal_protocol::space_names::SpaceSelector;

use crate::{
    protocol::operations::{Ended, Failure},
    {
        log,
        notifications::{About, AlertKind},
    },
};

impl Spaces {
    /// A preparation that waits is told of once it starts. A removal that
    /// ended the preparation took the workspace, so nobody is told.
    pub(crate) fn report_preparation_failure(
        &self,
        daemon: &Arc<dyn Daemon>,
        (id, worktree): (&SpaceId, Option<&WorktreeId>),
        operation: &str,
    ) -> tokio::task::JoinHandle<()> {
        let (daemon, id, operation) = (daemon.clone(), id.clone(), operation.to_owned());
        let worktree = worktree.cloned();
        tokio::spawn(async move {
            if let Some(Ended::Failed(failure)) = daemon.spaces().operations.ended(&operation).await
            {
                let prepared = (&id, worktree.as_ref());
                (daemon.spaces())
                    .tell_preparation_failure(&*daemon, prepared, &failure)
                    .await;
            }
        })
    }

    pub(crate) async fn tell_preparation_failure(
        &self,
        daemon: &dyn Daemon,
        (id, worktree): (&SpaceId, Option<&WorktreeId>),
        failure: &Failure,
    ) {
        let Ok(workspace) = self.workspace_at(&SpaceSelector::id(id), worktree).await else {
            return;
        };
        let (name, number) = (&workspace.name, workspace.number);
        let reason = (failure.message().map(str::to_owned))
            .or_else(|| workspace.error.clone())
            .unwrap_or_else(|| format!("{:?}", failure.code()));
        let message = match worktree {
            Some(_) => {
                let w = workspace.repository.worktree.number;
                let machine = daemon.machines().this_machine().await.ok().flatten();
                let retry = shoal_protocol::model::setup_command(w, machine.as_ref());
                format!(
                    "The setup of worktree w{w}, which {name} holds, failed: {reason}; `{retry}` retries it"
                )
            }
            None => format!(
                "The preparation of {name} failed: {reason}; `shoal setup {number}` retries it, and `shoal rm {number}` removes the workspace",
                number = Selector::from(number)
            ),
        };
        let about = About::space(name, id);
        let kind = AlertKind::PreparationFailed;
        if let Err(error) = daemon
            .coordination()
            .record_notification(daemon.coordination_daemon(), about, kind, message)
            .await
        {
            log!("preparation failure of {name} not reported: {error:#}");
        }
    }
}
