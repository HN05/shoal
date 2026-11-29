//! What reviews need of the rest of the daemon, which [`Manager`] gives
//! them.
use shoal_daemon_base::callers::Caller;
use shoal_protocol::hub::Member;
use shoal_protocol::protocol::{Body, Operation};
use shoal_reviews::daemon::{
    Alerts, Approvals, Daemon, Links, Machines, Notices, Permissions, Proposals,
};
use shoal_store::Write;
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::PathBuf;

use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::repository::Selector;
use shoal_protocol::space_names::{SpaceName, SpaceSelector};
use shoal_protocol::{
    item_numbers::ItemNumber,
    reviews::ReviewId,
    threads::{NewPost, Thread, ThreadNumber, ThreadSpace},
};
use shoal_refs::CommitId;
use shoal_reviews::daemon::{
    Admission, AwaitedPost, Environments, FindingThread, Forge, LocalConfig, Messages, Queue,
    Records, Repositories, Settings, SpaceRecords, Spaces, ThreadRecords, Threads, Worktrees,
};

use super::{
    Manager,
    agent_queue::{self, OneShotAdmission, Serving},
    alerts::{About, AlertKind, NewAlert},
    notifications::Source,
};
use crate::{
    config::Effective,
    forge::{
        ForgeRepo,
        items::{action::Action, link::ItemKind, reference::ItemRef, review::NewReview},
    },
    model::{Repository, Space, Workspace},
    protocol::ItemContext,
};
use shoal_forge::transport::account::Account;

impl Daemon for Manager {
    fn spaces(&self) -> &dyn Spaces {
        self
    }

    fn worktrees(&self) -> &dyn Worktrees {
        self
    }

    fn repositories(&self) -> &dyn Repositories {
        self
    }

    fn local_config(&self) -> &dyn LocalConfig {
        self
    }

    fn settings(&self) -> &dyn Settings {
        self
    }

    fn environments(&self) -> &dyn Environments {
        self
    }

    fn threads(&self) -> &dyn Threads {
        self
    }

    fn queue(&self) -> &dyn Queue {
        self
    }

    fn messages(&self) -> &dyn Messages {
        self
    }

    fn alerts(&self) -> &dyn Alerts {
        self
    }

    fn forge(&self) -> &dyn Forge {
        self
    }

    fn machines(&self) -> &dyn Machines {
        self
    }

    fn links(&self) -> &dyn Links {
        self
    }

    fn permissions(&self) -> &dyn Permissions {
        self
    }

    fn notices(&self) -> &dyn Notices {
        self
    }

    fn approvals(&self) -> &dyn Approvals {
        self
    }

    fn proposals(&self) -> &dyn Proposals {
        self
    }
}

impl Spaces for Manager {
    fn workspace<'a>(&'a self, selector: &'a SpaceSelector) -> BoxFuture<'a, Result<Workspace>> {
        Box::pin(self.spaces.workspace(selector))
    }

    fn workspace_by_id<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Workspace>> {
        Box::pin(self.spaces.workspace_by_id(id))
    }

    fn space<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Space>> {
        Box::pin(self.spaces.space_by_id(id))
    }
}

impl Worktrees for Manager {
    fn verify_worktree<'a>(&'a self, workspace: &'a Workspace) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.spaces.verify_worktree(self, workspace))
    }

    fn head<'a>(&'a self, workspace: &'a Workspace) -> BoxFuture<'a, Result<CommitId>> {
        Box::pin(shoal_daemon_base::workspace_heads::current_head(workspace))
    }

    fn diff_base<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<CommitId>> {
        Box::pin(async move {
            let selector = SpaceSelector::id(id);
            Ok(self.spaces.diff_base(self, &selector).await?.commit)
        })
    }
}

impl Repositories for Manager {
    fn repository<'a>(&'a self, id: &'a RepositoryId) -> BoxFuture<'a, Result<Repository>> {
        Box::pin(self.repositories.repository(id))
    }

    fn select_repository(&self, selector: Selector) -> BoxFuture<'_, Result<Repository>> {
        Box::pin(self.repositories.repository(selector))
    }

    fn repositories(&self) -> BoxFuture<'_, Result<Vec<Repository>>> {
        Box::pin(self.repositories.list())
    }
}

impl LocalConfig for Manager {
    fn false_positives_path<'a>(
        &'a self,
        id: &'a RepositoryId,
    ) -> BoxFuture<'a, Result<Option<PathBuf>>> {
        Box::pin(self.repositories.false_positives_path(id))
    }

    fn writable_false_positives_path<'a>(
        &'a self,
        id: &'a RepositoryId,
    ) -> BoxFuture<'a, Result<PathBuf>> {
        Box::pin(self.repositories.writable_false_positives_path(id))
    }
}

impl Settings for Manager {
    fn settings<'a>(&'a self, workspace: &'a Workspace) -> BoxFuture<'a, Result<Effective>> {
        Box::pin(self.repositories.workspace_settings(self, workspace))
    }

    fn settings_with_templates<'a>(
        &'a self,
        workspace: &'a Workspace,
    ) -> BoxFuture<'a, Result<Effective>> {
        Box::pin(
            self.repositories
                .workspace_settings_with_templates(self, workspace),
        )
    }

    fn repository_settings<'a>(&'a self, id: &'a RepositoryId) -> BoxFuture<'a, Result<Effective>> {
        Box::pin(self.repositories.space_settings_in(Some(id)))
    }
}

impl Environments for Manager {
    fn environment<'a>(
        &'a self,
        workspace: &'a Workspace,
        settings: &'a Effective,
    ) -> BoxFuture<'a, Result<BTreeMap<String, OsString>>> {
        Box::pin(self.spaces.hook_environment(
            self,
            workspace,
            Some(workspace.repository()),
            settings,
        ))
    }
}

impl Queue for Manager {
    fn admit<'a>(
        &'a self,
        repository: &'a RepositoryId,
        space: &'a SpaceId,
        after_stop: bool,
        stop: Box<dyn FnOnce() + Send + Sync>,
    ) -> BoxFuture<'a, Result<Box<dyn Admission + 'a>>> {
        Box::pin(async move {
            let queued_after = self.store.read(agent_queue::last_seq).await?;
            let serving = Serving {
                space: space.clone(),
                queued_after,
            };
            let admission =
                (self.agents.agent_queue()).request_oneshot(repository, serving, after_stop, stop);
            Ok(Box::new(QueueAdmission(admission)) as Box<dyn Admission>)
        })
    }

    fn hold_admission(&self, repository: &RepositoryId) {
        self.agents.agent_queue().hold_oneshot(repository);
    }
}

impl Messages for Manager {
    fn message<'a>(
        &'a self,
        id: &'a SpaceId,
        kind: AlertKind,
        message: String,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.agents.queue_agent_message(id, kind, message))
    }
}

impl Alerts for Manager {
    fn tell_space<'a>(
        &'a self,
        id: &'a SpaceId,
        kind: AlertKind,
        message: String,
    ) -> BoxFuture<'a, bool> {
        Box::pin(self.coordination.tell_space(self, id, kind, message))
    }

    fn tell_coordinator<'a>(
        &'a self,
        name: &'a SpaceName,
        id: &'a SpaceId,
        kind: AlertKind,
        message: String,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let about = About::space(name, id);
            let alert = NewAlert::shoal(kind, about, message);
            (self.coordination)
                .tell_coordinator(self, alert, false, Source::Daemon)
                .await;
        })
    }
}

impl Machines for Manager {
    fn machines_seen<'a>(
        &'a self,
        caller: Option<&'a Caller>,
    ) -> BoxFuture<'a, Result<Vec<Member>>> {
        Box::pin(self.hub.machines_seen(self, caller))
    }

    fn ask_machine<'a>(
        &'a self,
        machine: &'a Member,
        operation: Operation,
        caller: Option<&'a Caller>,
    ) -> BoxFuture<'a, Result<Body>> {
        Box::pin(self.hub.ask_machine(self, machine, operation, caller))
    }
}

impl Threads for Manager {
    fn review_threads_changed<'a>(&'a self, workspace: &'a Workspace) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            self.signals.thread_changed();
            let spaces = [workspace.id.clone()];
            self.coordination
                .keep_code_versions(self, workspace.repository(), spaces)
                .await;
        })
    }

    fn post_in_thread<'a>(
        &'a self,
        caller: &'a Caller,
        thread: ItemNumber,
        text: String,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            let post = NewPost {
                text,
                ..NewPost::default()
            };
            let number = ThreadNumber::Full(thread);
            let posted = (self.coordination).post_to_thread(
                self,
                Some(caller),
                number,
                post,
                Vec::new(),
                Vec::new(),
                Vec::new(),
            );
            posted.await.map(drop)
        })
    }
}

/// A one-shot run's admission in the daemon's agent queue.
struct QueueAdmission<'a>(OneShotAdmission<'a>);

impl Admission for QueueAdmission<'_> {
    fn admitted(&mut self) -> BoxFuture<'_, ()> {
        Box::pin(self.0.admitted())
    }

    fn keep(self: Box<Self>) {
        self.0.keep();
    }
}

impl Forge for Manager {
    fn forge_account<'a>(
        &'a self,
        workspace: &'a Workspace,
    ) -> BoxFuture<'a, Result<(ForgeRepo, Account)>> {
        Box::pin(self.links.workspace_forge_account(workspace))
    }

    fn post<'a>(
        &'a self,
        workspace: &'a Workspace,
        pull: &'a ItemRef,
        review: NewReview,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            let target = ItemContext::space(SpaceSelector::id(&workspace.id)).into();
            let pull = Some(pull.clone().into());
            let action = Action::Review(review);
            (self
                .links
                .item_action(self, &target, ItemKind::Pr, pull, action, None))
            .await?;
            Ok(())
        })
    }
}

/// The spaces' records and their findings' threads, as reviews read and
/// write them in their own connections and transactions.
pub(crate) struct ReviewRecords;

impl Records for ReviewRecords {
    fn spaces(&self) -> &dyn SpaceRecords {
        self
    }

    fn threads(&self) -> &dyn ThreadRecords {
        self
    }
}

impl SpaceRecords for ReviewRecords {
    fn space_name(&self, db: &rusqlite::Connection, id: &SpaceId) -> Result<Option<SpaceName>> {
        super::spaces::space_name(db, id)
    }

    fn thread_space(&self, db: &rusqlite::Connection, id: &SpaceId) -> Result<ThreadSpace> {
        super::threads::thread_space(db, id)
    }

    fn workspaces(
        &self,
        db: &rusqlite::Connection,
        repository: Option<&RepositoryId>,
    ) -> Result<Vec<SpaceId>> {
        super::spaces::workspace_ids(db, repository)
    }
}

impl ThreadRecords for ReviewRecords {
    fn open_finding(&self, tx: &Write<'_>, finding: &FindingThread<'_>) -> Result<i64> {
        let code = (finding.code.iter())
            .map(|code| super::threads::findings::FindingCode {
                commit: &code.commit,
                at: &code.at,
                snippet: code.snippet.as_deref(),
            })
            .collect();
        let finding = super::threads::findings::FindingThread {
            review: finding.review,
            workspace: finding.workspace,
            severity: finding.severity,
            title: finding.title,
            body: finding.body,
            code,
        };
        super::threads::findings::open(tx, &finding)
    }

    fn fixed_finding(
        &self,
        db: &rusqlite::Connection,
        workspace: &SpaceId,
        number: ItemNumber,
    ) -> Result<Option<i64>> {
        super::threads::findings::fixed_finding(db, workspace, number)
    }

    fn reopen_finding(
        &self,
        tx: &Write<'_>,
        workspace: &SpaceId,
        thread: i64,
        why: &str,
    ) -> Result<bool> {
        super::threads::findings::reopen(tx, workspace, thread, why)
    }

    fn drop_review_threads(&self, tx: &Write<'_>, review: ReviewId) -> Result<()> {
        super::threads::findings::drop_of_review(tx, review)
    }

    fn release_review_threads(&self, tx: &Write<'_>, review: ReviewId) -> Result<()> {
        super::threads::findings::release_of_review(tx, review)
    }

    fn review_threads(&self, db: &rusqlite::Connection, review: ReviewId) -> Result<Vec<Thread>> {
        super::threads::findings::of_review(db, review)
    }

    fn threads(&self, db: &rusqlite::Connection, ids: &[i64]) -> Result<Vec<Thread>> {
        super::threads::findings::by_ids(db, ids)
    }

    fn awaiting_answers(&self, db: &rusqlite::Connection) -> Result<Vec<AwaitedPost>> {
        let awaited = super::threads::findings::awaiting_answers(db)?;
        Ok((awaited.into_iter())
            .map(|awaited| AwaitedPost {
                thread: awaited.thread,
                post: awaited.post,
            })
            .collect())
    }
}

pub(super) mod gate;

#[cfg(test)]
mod tests;
