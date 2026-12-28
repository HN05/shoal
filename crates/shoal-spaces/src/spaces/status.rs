use crate::Spaces;
use crate::daemon::Daemon;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::status::{Attention, IssueStatus, SpaceDetail, SpaceStatus};
use shoal_store::{Key, space_records::SpaceKind, watches::Interest};

use anyhow::Result;

use crate::{
    config::permissions::Permissions,
    forge::activity::status::PrStatus,
    model::{Completion, RepositoryPart, Space},
    {approvals, store, workspace_files},
};
use shoal_protocol::space_names::SpaceSelector;
use shoal_protocol::{
    executions::{ProxyRetry, TurnRetry},
    links::{issue, pr::Registration},
};

pub fn terminal_interests(id: &SpaceId) -> [Interest; 4] {
    let key = Key::new(id.as_str());
    [
        Interest::one::<SpaceKind>(key.clone()),
        Interest::one::<super::done::rows::CompletionKind>(key.clone()),
        Interest::one::<crate::progress::rows::ProgressKind>(key),
        Interest::in_space::<crate::ready_marks::ReviewKind>(id),
    ]
}

pub struct SpaceRecords {
    pub issues: Vec<issue::Registration>,
    pub pr_cleanup: Option<Registration>,
    pub completion: Option<Completion>,
}

impl Spaces {
    pub async fn space_status(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
    ) -> Result<SpaceStatus> {
        let status = self.recorded_status(daemon, selector).await?;
        let space = self.space_with_task(selector).await?;
        let (prs, issue_states) = self.linked_states(daemon, &space, &status).await;
        Ok(SpaceStatus {
            prs,
            issue_states,
            ..status
        })
    }

    /// The status without the states of its PRs and issues, which only their
    /// forge holds.
    pub async fn recorded_status(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
    ) -> Result<SpaceStatus> {
        let space = self.space_with_task(selector).await?;
        let (permissions, permissions_error) = match self.status_permissions(daemon, &space).await {
            Ok(permissions) => (Some(permissions), None),
            Err(error) => (None, Some(format!("{error:#}"))),
        };
        let cleanup_reason = self.cleanup_reason(daemon, &space).await;
        let cleanup_at = self.cleanup_at(&space.id);
        let cleanup_error = self.workspace_cleanup_problem(&space.id);
        let records = self.space_records(daemon, &space.id).await?;
        let space = self.space_detail(daemon, space).await?;
        let attention = self.attention(daemon, &space).await?;
        let jobs = daemon.runner().linked_job_spaces(space.id()).await?;
        let waiting_jobs = daemon.runner().linked_waiting_jobs(space.id()).await?;
        let queued_agent = queued_agent(daemon, space.id()).await;
        let (turn_retry, proxy_retry) = self.agent_retries(daemon, space.id()).await?;
        let conversion = self.conversion_status(daemon, space.id()).await?;
        let running_units = self.slow_record.running_for(space.id());
        Ok(SpaceStatus {
            space,
            issues: records.issues,
            completion: records.completion,
            pr_cleanup: records.pr_cleanup,
            attention,
            prs: Vec::new(),
            issue_states: Vec::new(),
            permissions,
            permissions_error,
            cleanup_reason,
            cleanup_at,
            cleanup_error,
            jobs,
            waiting_jobs,
            queued_agent,
            turn_retry,
            proxy_retry,
            machine: None,
            tokens: None,
            conversion,
            running_units,
        })
    }

    async fn status_permissions(&self, daemon: &dyn Daemon, space: &Space) -> Result<Permissions> {
        (daemon.coordination().space_permissions(
            daemon.coordination_daemon(),
            &space.id,
            space.repository_id(),
        ))
        .await
    }

    async fn space_detail(&self, daemon: &dyn Daemon, space: Space) -> Result<SpaceDetail> {
        Ok(match space.into_workspace() {
            Ok(workspace) => {
                let mut status =
                    (self.worktree_status(daemon, &SpaceSelector::id(&workspace.id))).await?;
                add_asleep_details(daemon, &mut status.workspace).await;
                self.add_tree_elsewhere(daemon, &mut status.workspace).await;
                SpaceDetail::Workspace(Box::new(status))
            }
            Err(mut chat) => {
                add_asleep_details(daemon, &mut chat).await;
                self.add_tree_elsewhere(daemon, &mut chat).await;
                self.add_job(daemon, &mut chat).await?;
                SpaceDetail::Chat {
                    chat: Box::new(chat),
                }
            }
        })
    }

    async fn add_job(&self, daemon: &dyn Daemon, space: &mut Space) -> Result<()> {
        if space.task().is_none() {
            return Ok(());
        }
        space.job = daemon.runner().space_job(&space.id).await?;
        if space.job.is_some() {
            space.usage = self.workspace_usage(&space.id);
        }
        Ok(())
    }

    async fn attention(&self, daemon: &dyn Daemon, space: &SpaceDetail) -> Result<Attention> {
        let unread_notifications = self.notifications.unread_of_space(space.id()).await?;
        let waiting_threads = self.waiting_threads(daemon, space.id()).await?;
        let id = space.id().to_owned();
        self.store
            .read(move |db| {
                Ok(Attention {
                    unread_notifications,
                    waiting_threads,
                    pending_approvals: approvals::pending_count(db, &id)?,
                    attached_files: workspace_files::count(db.state(), &id),
                })
            })
            .await
    }

    async fn agent_retries(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
    ) -> Result<(Option<TurnRetry>, Option<ProxyRetry>)> {
        let state = self.store.state();
        let turn_retry = self.records.wakes().turn_retry(&state, id);
        let executions = store::executions(&state, id)?;
        Ok((turn_retry, daemon.executions().proxy_retry(&executions)))
    }

    pub async fn space_records(&self, daemon: &dyn Daemon, id: &SpaceId) -> Result<SpaceRecords> {
        Ok(SpaceRecords {
            issues: daemon.links().issue_registrations(id).await?,
            pr_cleanup: daemon.links().pr_registration(id).await?,
            completion: self.completion(id).await?,
        })
    }

    async fn linked_states(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
        status: &SpaceStatus,
    ) -> (Vec<PrStatus>, Vec<IssueStatus>) {
        if status.issues.is_empty() && status.pr_cleanup.is_none() {
            return (Vec::new(), Vec::new());
        }
        let remote = self.item_origin(daemon, space).await;
        (daemon
            .items()
            .linked_states(&remote, status.pr_cleanup.as_ref(), &status.issues))
        .await
    }

    async fn item_origin(&self, daemon: &dyn Daemon, space: &Space) -> Result<Option<String>> {
        let path = daemon.items().origin_path(space).await?;
        self.file_access
            .checked(&self.notifications, &path, shoal_git::origin_url(&path))
            .await
    }
}

/// The queued launch or restore of the agent of the space `id`, as the
/// queue lists it.
async fn queued_agent(
    daemon: &dyn Daemon,
    id: &SpaceId,
) -> Option<shoal_protocol::model::QueueEntry> {
    match daemon.agents().agent_queue_entry(id).await {
        Ok(entry) => entry.filter(shoal_protocol::model::QueueEntry::listed),
        Err(error) => {
            crate::log!("the queued agent of {id} unread: {error:#}");
            None
        }
    }
}

async fn add_asleep_details<W: RepositoryPart>(daemon: &dyn Daemon, space: &mut Space<W>) {
    if !space.space_state.agent.asleep() {
        return;
    }
    let (id, Some(asleep)) = (&space.id, space.asleep.as_mut()) else {
        return;
    };
    match daemon.leases().kept_leases(id).await {
        Ok(keeps) => asleep.keeps = keeps,
        Err(error) => crate::log!("leases the agent of {id} keeps unread: {error:#}"),
    }
    match daemon.agents().asleep_hold(id).await {
        Ok(held) => asleep.held = held,
        Err(error) => crate::log!("what holds back the restore of {id} unread: {error:#}"),
    }
}
