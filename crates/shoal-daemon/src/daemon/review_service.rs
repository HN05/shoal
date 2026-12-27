//! What reviews need of the rest of the daemon, which [`Manager`] gives
//! them.
use shoal_daemon_base::callers::Caller;
use shoal_daemon_base::callers::reach::Question;
use shoal_protocol::hub::Member;
use shoal_protocol::launches::{Launch, LaunchSource};
use shoal_protocol::protocol::Launched;
use shoal_protocol::protocol::{Body, Operation};
use shoal_protocol::references::WrittenIn;
use shoal_reviews::daemon::{Agents, Alerts, Daemon, Machines, Notices, Stalled};
use shoal_reviews::request::ReviewerStart;
use shoal_store::{Read, State, Write};
use std::sync::Arc;

use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::repository::Selector;
use shoal_protocol::space_names::{SpaceName, SpaceSelector};
use shoal_protocol::time::UnixTime;
use shoal_protocol::{
    item_numbers::ItemNumber,
    reviews::ReviewId,
    threads::{NewPost, Resolving, Thread, ThreadNumber, ThreadSpace},
};
use shoal_refs::CommitId;
use shoal_reviews::daemon::{
    FindingThread, Forge, ForgeCommentThread, ForgeThreads, Messages, NewReviewer, Pulls, Records,
    Repositories, ReviewerMove, ReviewerSpaces, Scope, Settings, SpaceRecords, Spaces,
    ThreadRecords, Threads, Worktrees,
};

use super::{
    Manager,
    alerts::{About, AlertKind, NewAlert},
    notifications::Source,
};
use crate::{
    config::Effective,
    forge::{
        PullRequest,
        capability::Capability,
        items::{
            action::{Action, ThreadChange},
            link::ItemKind,
            reference::{ItemInput, ItemRef},
            review::NewReview,
        },
        numbers::PullNumber,
    },
    model::{Repository, Space, Workspace},
    protocol::ItemContext,
};
use shoal_forge::activity::view::ViewRequests as _;

impl Daemon for Manager {
    fn spaces(&self) -> &dyn Spaces {
        self
    }

    fn reviewer_spaces(&self) -> &dyn ReviewerSpaces {
        self
    }

    fn pulls(&self) -> &dyn Pulls {
        self
    }

    fn scope(&self) -> &dyn Scope {
        self
    }

    fn worktrees(&self) -> &dyn Worktrees {
        self
    }

    fn repositories(&self) -> &dyn Repositories {
        self
    }

    fn settings(&self) -> &dyn Settings {
        self
    }

    fn threads(&self) -> &dyn Threads {
        self
    }

    fn messages(&self) -> &dyn Messages {
        self
    }

    fn agents(&self) -> &dyn Agents {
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

    fn notices(&self) -> &dyn Notices {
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

    fn selected_space<'a>(&'a self, selector: &'a SpaceSelector) -> BoxFuture<'a, Result<Space>> {
        Box::pin(self.spaces.space(selector))
    }

    fn pull_owner<'a>(
        &'a self,
        repository: &'a RepositoryId,
        pull: &'a PullRequest,
    ) -> BoxFuture<'a, Result<Option<Workspace>>> {
        Box::pin(self.spaces.pull_owner(repository, pull))
    }
}

impl Scope for Manager {
    fn reaches<'a>(
        &'a self,
        caller: &'a Caller,
        id: &'a SpaceId,
        question: Question,
    ) -> BoxFuture<'a, Result<bool>> {
        Box::pin(self.coordination.reaches(self, caller, id, question))
    }
}

impl ReviewerSpaces for Manager {
    fn create_reviewer<'a>(&'a self, new: &'a NewReviewer) -> BoxFuture<'a, Result<Workspace>> {
        Box::pin(self.spaces.create_reviewer_workspace(
            self,
            &new.repository,
            new.parent.clone(),
            &new.commit,
            new.name.clone(),
        ))
    }

    fn move_reviewer<'a>(
        &'a self,
        space: &'a SpaceId,
        commit: &'a CommitId,
    ) -> BoxFuture<'a, Result<ReviewerMove>> {
        Box::pin(async move {
            let moved = self.spaces.move_reviewer_workspace(self, space, commit);
            Ok(match moved.await? {
                shoal_spaces::workspace::reviewers::ReviewerMove::Moved => ReviewerMove::Moved,
                shoal_spaces::workspace::reviewers::ReviewerMove::Creating => {
                    ReviewerMove::Creating
                }
            })
        })
    }

    fn creating<'a>(&'a self, space: &'a SpaceId) -> BoxFuture<'a, Result<bool>> {
        Box::pin(self.spaces.reviewer_creating(space))
    }

    fn fetch_pull<'a>(
        &'a self,
        repository: &'a RepositoryId,
        pull: &'a PullRequest,
    ) -> BoxFuture<'a, Result<(CommitId, CommitId)>> {
        Box::pin(self.spaces.fetch_pull(self, repository, pull))
    }
}

impl Pulls for Manager {
    fn read_pull<'a>(
        &'a self,
        caller: &'a Caller,
        context: &'a ItemContext,
        item: &'a ItemInput,
    ) -> BoxFuture<'a, Result<(RepositoryId, PullRequest)>> {
        Box::pin(self.links.context_pull_request(self, context, item, caller))
    }
}

impl Worktrees for Manager {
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
    fn select_repository(&self, selector: Selector) -> BoxFuture<'_, Result<Repository>> {
        Box::pin(self.repositories.repository(selector))
    }
}

impl Settings for Manager {
    fn settings<'a>(&'a self, workspace: &'a Workspace) -> BoxFuture<'a, Result<Effective>> {
        Box::pin(self.repositories.workspace_settings(self, workspace))
    }

    fn repository_settings<'a>(&'a self, id: &'a RepositoryId) -> BoxFuture<'a, Result<Effective>> {
        Box::pin(self.repositories.space_settings_in(Some(id)))
    }
}

impl Notices for Manager {
    fn notify(&self, about: About, kind: AlertKind, message: String) -> BoxFuture<'_, ()> {
        Box::pin(self.coordination.notify_about(self, about, kind, message))
    }
}

impl Messages for Manager {
    fn message<'a>(
        &'a self,
        id: &'a SpaceId,
        kind: AlertKind,
        message: String,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.agents.queue_agent_message(self, id, kind, message))
    }
}

impl Agents for Manager {
    fn stalled<'a>(
        &'a self,
        id: &'a SpaceId,
        before: UnixTime,
    ) -> BoxFuture<'a, Result<Option<Stalled>>> {
        Box::pin(async move {
            let stalled = self.agents.stalled_agent(self, id, before).await?;
            Ok(stalled.map(|stalled| Stalled {
                turn: stalled.turn,
                asleep: stalled.asleep,
            }))
        })
    }
}

impl Alerts for Manager {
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
    fn machines_seen<'a>(&'a self, caller: &'a Caller) -> BoxFuture<'a, Result<Vec<Member>>> {
        Box::pin(self.hub.machines_seen(self, caller))
    }

    fn ask_machine<'a>(
        &'a self,
        machine: &'a Member,
        operation: Operation,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<Body>> {
        Box::pin(self.hub.ask_machine(self, machine, operation, caller))
    }
}

impl Threads for Manager {
    fn review_threads_changed<'a>(&'a self, workspace: &'a Workspace) -> BoxFuture<'a, ()> {
        let changed = super::threads::findings::changed(workspace);
        Box::pin(self.coordination.follow_up(self, changed))
    }

    fn post_for_user<'a>(
        &'a self,
        thread: &'a Thread,
        text: String,
    ) -> BoxFuture<'a, Result<Thread>> {
        let post = NewPost {
            text,
            ..NewPost::default()
        };
        let number = ThreadNumber::Full(thread.number);
        let (files, code, edits) = (Vec::new(), Vec::new(), Vec::new());
        Box::pin(self.coordination.post_to_thread(
            self,
            Caller::root(),
            number,
            post,
            files,
            code,
            edits,
            &WrittenIn::PlainText,
        ))
    }

    fn dismiss<'a>(&'a self, thread: &'a Thread, by: String) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            self.coordination.dismiss_finding(self, thread, by).await?;
            Ok(())
        })
    }

    fn reopen<'a>(&'a self, thread: &'a Thread) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            let number = ThreadNumber::Full(thread.number);
            let reopening = Resolving::default();
            (self.coordination)
                .resolve_thread(self, Caller::root(), number, reopening)
                .await?;
            Ok(())
        })
    }
}

impl Forge for Manager {
    fn review_threads<'a>(
        &'a self,
        space: &'a Space,
        pull: &'a ItemRef,
    ) -> BoxFuture<'a, Result<ForgeThreads>> {
        Box::pin(async move {
            let workdir = space.workdir.path();
            let (forge, account) = self.links.origin_forge_account(workdir).await?;
            pull.belongs_to(&forge)?;
            let number = PullNumber::new(pull.number().get());
            let user_account = self.links.user_account();
            let (reviews, agent, user) = tokio::try_join!(
                forge.pr_reviews(&account, number),
                forge.account_login(&account),
                forge.signed_in_login(&user_account),
            )?;
            Ok(ForgeThreads {
                reviews,
                agent,
                user,
                resolves: forge.supports(Capability::ResolveThreads),
            })
        })
    }

    fn post<'a>(
        &'a self,
        space: &'a SpaceId,
        pull: &'a ItemRef,
        review: NewReview,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            let target = ItemContext::space(SpaceSelector::id(space)).into();
            let pull = Some(pull.clone().into());
            let action = Action::Review(review);
            (self
                .links
                .item_action(self, &target, ItemKind::Pr, pull, action, Caller::root()))
            .await?;
            Ok(())
        })
    }

    fn change_thread<'a>(
        &'a self,
        space: &'a SpaceId,
        pull: &'a ItemRef,
        change: ThreadChange,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            let target = ItemContext::space(SpaceSelector::id(space)).into();
            let pull = Some(pull.clone().into());
            let action = Action::Thread(change);
            (self
                .links
                .item_action(self, &target, ItemKind::Pr, pull, action, Caller::root()))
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
    fn thread_space(&self, db: &Read<'_>, id: &SpaceId) -> Result<ThreadSpace> {
        super::threads::thread_space(db, id)
    }

    fn workspaces(&self, state: &State, repository: Option<&RepositoryId>) -> Vec<SpaceId> {
        super::spaces::workspace_ids(state, repository)
    }

    fn agent(&self, state: &State, id: &SpaceId) -> Option<shoal_protocol::agent::Agent> {
        let saved = shoal_agents::saved_agents::rows::of_space(state, id);
        let queued = shoal_agents::queue::store::queued_agent(state, id);
        shoal_spaces::spaces::sessions::StoredAgents::of(state, id, &saved, queued).agent()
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
            reviewer: finding.reviewer,
            workspace: finding.workspace,
            severity: finding.severity,
            title: finding.title,
            body: finding.body,
            code,
        };
        super::threads::findings::open(tx, &finding)
    }

    fn open_forge_comment(&self, tx: &Write<'_>, comment: &ForgeCommentThread<'_>) -> Result<i64> {
        let code = (comment.code.iter())
            .map(|code| super::threads::findings::FindingCode {
                commit: &code.commit,
                at: &code.at,
                snippet: code.snippet.as_deref(),
            })
            .collect();
        let comment = super::threads::findings::ForgeComment {
            review: comment.review,
            workspace: comment.workspace,
            author: comment.author,
            body: comment.body,
            post: comment.post,
            code,
        };
        super::threads::findings::open_forge_comment(tx, &comment)
    }

    fn fixed_finding(
        &self,
        db: &Read<'_>,
        workspace: &SpaceId,
        number: ItemNumber,
    ) -> Result<Option<i64>> {
        super::threads::findings::fixed_finding(db, workspace, number)
    }

    fn reopen_finding(
        &self,
        tx: &Write<'_>,
        spaces: (&SpaceId, &SpaceId),
        thread: i64,
        why: &str,
    ) -> Result<bool> {
        super::threads::findings::reopen(tx, spaces, thread, why)
    }

    fn drop_review_threads(&self, tx: &Write<'_>, review: ReviewId) -> Result<()> {
        super::threads::findings::drop_of_review(tx, review)
    }

    fn release_review_threads(&self, tx: &Write<'_>, review: ReviewId) -> Result<()> {
        super::threads::findings::release_of_review(tx, review)
    }

    fn review_threads(&self, db: &Read<'_>, review: ReviewId) -> Result<Vec<Thread>> {
        super::threads::findings::of_review(db, review)
    }

    fn threads(&self, db: &Read<'_>, ids: &[i64]) -> Result<Vec<Thread>> {
        super::threads::findings::by_ids(db, ids)
    }
}

/// Start the agent a review request made the reviewer's workspace for: in
/// the `review` mode in that workspace, on this machine, as the daemon,
/// since the request passed its own checks.
pub(crate) async fn start_reviewer(
    manager: &Arc<Manager>,
    start: ReviewerStart,
) -> Result<Launched> {
    let ReviewerStart {
        space,
        agent,
        model,
        task,
    } = start;
    let launch = Launch::of_reviewer(&space, agent, model, vec![task]);
    let daemon = manager.daemon();
    let launched = (manager.spaces).launch(&daemon, launch, LaunchSource::Manual, Caller::root());
    launched.await?.launched()
}

#[cfg(test)]
mod tests;
