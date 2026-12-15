//! Review requests: what a request reviews, and the reviewer it wakes or
//! starts for that, as `docs/design/reviews.md` describes them.
use std::num::NonZeroU32;

use anyhow::{Context as _, Result, bail, ensure};
use shoal_daemon_base::callers::{Caller, Requester as _};
use shoal_daemon_base::claims::{ClaimKind, Wanted};
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    alerts::AlertKind,
    protocol::ItemContext,
    reviews::{RequestTarget, ReviewRequest},
    space_names::{SpaceName, SpaceSelector},
    time::UnixTime,
};
use shoal_refs::CommitId;

use crate::{
    Reviews,
    agent::{Agent, ModelChoice},
    config::{Effective, repo::ReviewUnit},
    daemon::{Daemon, NewReviewer},
    forge::{PullRequest, items::reference::ItemRef},
    git::series::SeriesCommit,
    model::Workspace,
    reviews::{Review, ReviewId, ReviewState, ReviewTarget},
    series,
    store::{self, select},
};

mod commits;
mod design;
mod plan;
mod task;

use plan::Plan;

/// What a request did: the review it asked for, and the start of the
/// reviewer it made the workspace of, none for one it woke or that
/// already reviews it, which its caller launches.
pub struct Requested {
    pub review: Review,
    pub start: Option<ReviewerStart>,
}

/// The agent to start in a new reviewer's workspace `space`: `agent`, with
/// `model` over its configured model and effort, in the `review` mode,
/// told `task`.
pub struct ReviewerStart {
    pub space: SpaceId,
    pub agent: Agent,
    pub model: ModelChoice,
    pub task: String,
}

/// What a request reviews, read: the repository, the workspace whose work
/// it is, none for a PR without one, the PR, the commit to review and the
/// one it is compared with.
struct Subject {
    repository: RepositoryId,
    reviewed: Option<Workspace>,
    pull: Option<PullRequest>,
    head: CommitId,
    base: CommitId,
}

impl Subject {
    /// What its review covers, posted to its PR when `post`.
    fn target(&self, post: bool) -> ReviewTarget {
        match &self.pull {
            None => ReviewTarget::Workspace,
            Some(pull) => ReviewTarget::Pr {
                url: pull.url.clone(),
                head: pull.head.clone(),
                base: pull.base.clone(),
                post,
            },
        }
    }

    /// The PR a reviewer reviews without a workspace, whose reviewers are
    /// its own.
    fn top_level_pull(&self) -> Option<&ItemRef> {
        match self.reviewed {
            Some(_) => None,
            None => self.pull.as_ref().map(|pull| &pull.url),
        }
    }

    /// What a request of it claims: its workspace, else its PR.
    fn claim_subject(&self) -> String {
        match (&self.reviewed, &self.pull) {
            (Some(workspace), _) => workspace.id.to_string(),
            (None, Some(pull)) => pull.url.to_string(),
            (None, None) => self.head.to_string(),
        }
    }

    /// The name of a new reviewer's space.
    fn reviewer_name(&self) -> SpaceName {
        let reviewed = match (&self.pull, &self.reviewed) {
            (Some(pull), _) => pull.number.selector().to_string(),
            (None, Some(workspace)) => workspace.name.to_string(),
            (None, None) => self.head.short().to_owned(),
        };
        SpaceName::derive(&format!("Review of {reviewed}"), "review")
    }
}

impl Reviews {
    /// Wake the reviewer of `request`'s target for a review of its head, or
    /// start one, as [`plan::plan`] decides.
    pub async fn request(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        request: ReviewRequest,
    ) -> Result<Requested> {
        let subject = subject(daemon, caller, &request.target).await?;
        // Held from the plan's read to the reviewer's message, so another
        // request of the same work, such as one after a cancel, never moves
        // the reviewer while this one does.
        let wanted = Wanted::exclusive(ClaimKind::ReviewRequest, [subject.claim_subject()]);
        let _claim = self.claims.take(wanted).await?;
        let settings = subject_settings(daemon, &subject).await?;
        let agent = reviewer_agent(request.agent.clone(), &settings)?;
        let target = subject.target(settings.review.post);
        let terms = Terms {
            check_after: NonZeroU32::new(settings.review.design_check_after),
            unit: settings.review.unit,
        };
        let rows = self.reviewer_rows(&subject).await?;
        let found = select::reviewer_of(&rows, &agent, subject.top_level_pull());
        let live = is_live(daemon, caller, found).await?;
        match plan::plan(found, live, request.fresh, &subject.head)? {
            Plan::Reviewing { review } => {
                let row = found.context("a pending review without its reviewer")?;
                let start = self
                    .resume(daemon, review, row, &subject, (&request.model, terms))
                    .await?;
                return Ok(Requested {
                    review: self.review(daemon, review).await?,
                    start,
                });
            }
            Plan::Wake { reviewer } => {
                let space = daemon.spaces().workspace_by_id(&reviewer).await?;
                let reviewer = (&space, &agent, &request.model);
                let woken = self.wake(daemon, &subject, &target, reviewer, terms);
                if let Some(requested) = woken.await? {
                    return Ok(requested);
                }
            }
            Plan::Start => {}
        }
        let parent = reviewer_parent(&subject, caller);
        let reviewer = (&agent, &request.model);
        (self.start(daemon, &subject, &target, parent, reviewer, terms)).await
    }

    /// The reviews reviewers wrote of `subject`'s workspace, or for a PR
    /// without one, of any PR, newest first.
    async fn reviewer_rows(&self, subject: &Subject) -> Result<Vec<select::ReviewerRow>> {
        let reviewed = subject
            .reviewed
            .as_ref()
            .map(|workspace| workspace.id.clone());
        let state = self.store.state();
        Ok(match &reviewed {
            Some(workspace) => store::by_reviewers(&state, workspace),
            None => store::by_top_level_reviewers(&state),
        })
    }

    /// Wake the reviewer in `space`, which runs `agent`, for a review of
    /// `subject`: the review is recorded, then its workspace moves to the
    /// commit to review, then it is told; or, where no agent of its own has
    /// started there, as after a launch that failed, its agent starts with
    /// `model`, told by its start. The review and its message follow
    /// `terms`. None when anyone but the user influenced the reviewer since
    /// the request found it, for a new reviewer to take the review.
    async fn wake(
        &self,
        daemon: &dyn Daemon,
        subject: &Subject,
        target: &ReviewTarget,
        (space, agent, model): (&Workspace, &Agent, &ModelChoice),
        terms: Terms,
    ) -> Result<Option<Requested>> {
        let reviewed = subject.reviewed.as_ref().unwrap_or(space);
        let earlier = self.earlier(daemon, subject, space).await?;
        let parts = commits_to_review(subject, (reviewed, space), terms, &earlier).await?;
        let starts = space.agent.is_none();
        let asked = (reviewed, space, parts.as_deref());
        let woken = Asked::Woken { untold: !starts };
        let recorded = self.record_request(subject, target, asked, (agent, woken));
        let Some(id) = recorded.await? else {
            return Ok(None);
        };
        let moved = daemon
            .reviewer_spaces()
            .move_reviewer(&space.id, &subject.head);
        if let Err(error) = moved.await {
            self.drop_request(id).await?;
            return Err(error);
        }
        let task = self.task(id, subject, space, &earlier, terms).await?;
        let start = match starts {
            true => Some(ReviewerStart {
                task,
                space: space.id.clone(),
                agent: agent.clone(),
                model: model.clone(),
            }),
            false => {
                self.tell(daemon, id, &space.id, task).await?;
                None
            }
        };
        Ok(Some(Requested {
            review: self.review(daemon, id).await?,
            start,
        }))
    }

    /// Finish handing review `id` of `subject` to the reviewer `row` names,
    /// which a request cut short may have left undone: the start of its
    /// agent when none started there, as after a launch that failed, else
    /// its move to the commit and its message while it is untold, as after
    /// a crash; none once it took the review. A start runs with `model`,
    /// and the message follows `terms`.
    async fn resume(
        &self,
        daemon: &dyn Daemon,
        id: ReviewId,
        row: &select::ReviewerRow,
        subject: &Subject,
        (model, terms): (&ModelChoice, Terms),
    ) -> Result<Option<ReviewerStart>> {
        let space = daemon.spaces().workspace_by_id(&row.reviewer).await?;
        let earlier = self.earlier(daemon, subject, &space).await?;
        let task = self.task(id, subject, &space, &earlier, terms).await?;
        if space.agent.is_none() {
            return Ok(Some(ReviewerStart {
                task,
                space: space.id,
                agent: row.agent.clone(),
                model: model.clone(),
            }));
        }
        let untold = store::untold(&self.store.state(), id);
        if untold {
            (daemon.reviewer_spaces())
                .move_reviewer(&space.id, &subject.head)
                .await?;
            self.tell(daemon, id, &space.id, task).await?;
        }
        Ok(None)
    }

    /// Tell the reviewer in `space` of review `id` with `task`, then record
    /// that it was told; nothing for a review cancelled meanwhile.
    async fn tell(
        &self,
        daemon: &dyn Daemon,
        id: ReviewId,
        space: &SpaceId,
        task: String,
    ) -> Result<()> {
        let state = store::state(&self.store.state(), id);
        if state != Some(ReviewState::Pending) {
            return Ok(());
        }
        daemon
            .messages()
            .message(space, AlertKind::Message, task)
            .await?;
        (self.store)
            .write(move |tx| {
                store::set_untold(tx, id, false);
                Ok(())
            })
            .await
    }

    /// Make a reviewer that runs `agent` with `model` for a review of
    /// `subject`, in a workspace at its commit below `parent`,
    /// for the caller to start its agent. The review and its
    /// first message follow `terms`.
    async fn start(
        &self,
        daemon: &dyn Daemon,
        subject: &Subject,
        target: &ReviewTarget,
        parent: SpaceId,
        (agent, model): (&Agent, &ModelChoice),
        terms: Terms,
    ) -> Result<Requested> {
        let new = NewReviewer {
            repository: subject.repository.clone(),
            parent,
            commit: subject.head.clone(),
            name: subject.reviewer_name(),
        };
        let space = daemon.reviewer_spaces().create_reviewer(&new).await?;
        let reviewed = subject.reviewed.as_ref().unwrap_or(&space);
        let earlier = self.earlier(daemon, subject, &space).await?;
        let parts = commits_to_review(subject, (reviewed, &space), terms, &earlier).await?;
        let asked = (reviewed, &space, parts.as_deref());
        let id = (self.record_request(subject, target, asked, (agent, Asked::New)))
            .await?
            .context("a new reviewer's review is recorded")?;
        let start = ReviewerStart {
            task: self.task(id, subject, &space, &earlier, terms).await?,
            space: space.id,
            agent: agent.clone(),
            model: model.clone(),
        };
        Ok(Requested {
            review: self.review(daemon, id).await?,
            start: Some(start),
        })
    }

    /// The finished reviews reviewers wrote of `subject`, oldest first,
    /// whose findings a request to the reviewer in `space` lists: those of
    /// its workspace, or for a PR without one, those of each of its
    /// reviewers, whatever their agent.
    async fn earlier(
        &self,
        daemon: &dyn Daemon,
        subject: &Subject,
        space: &Workspace,
    ) -> Result<Vec<Review>> {
        let workspaces = match (&subject.reviewed, subject.top_level_pull()) {
            (Some(workspace), _) => vec![workspace.id.clone()],
            (None, Some(pull)) => {
                let rows = store::by_top_level_reviewers(&self.store.state());
                select::reviewers_of_pull(&rows, pull)
            }
            (None, None) => vec![space.id.clone()],
        };
        let mut reviews = self.list(daemon, workspaces).await?;
        reviews
            .retain(|review| review.reviewer().is_some() && review.state == ReviewState::Finished);
        reviews.sort_by_key(|review| review.id);
        Ok(reviews)
    }

    /// Cancel the pending review `id` whose reviewer could not take it.
    pub async fn drop_request(&self, id: ReviewId) -> Result<()> {
        let (records, now) = (self.records.clone(), UnixTime::now());
        let cancelled = (self.store)
            .write(move |tx| store::cancel(tx, &*records, id, None, now))
            .await?;
        store::ensure_moved(cancelled)
    }

    /// Record the review of `reviewed`'s work that the reviewer in `space`,
    /// which runs `agent`, is `asked` for: one of the whole change, or one
    /// of each commit of `parts`, whose first it returns; none for a woken
    /// reviewer that anyone but the user influenced meanwhile.
    async fn record_request(
        &self,
        subject: &Subject,
        target: &ReviewTarget,
        (reviewed, space, parts): (&Workspace, &Workspace, Option<&[SeriesCommit]>),
        (agent, asked): (&Agent, Asked),
    ) -> Result<Option<ReviewId>> {
        let (reviewed, reviewer) = (reviewed.id.clone(), space.id.clone());
        let (head, base) = (subject.head.clone(), subject.base.clone());
        let (target, agent, now) = (target.clone(), agent.clone(), UnixTime::now());
        let parts = parts.map(<[SeriesCommit]>::to_vec);
        self.store
            .write(move |tx| {
                let commits = store::Commits {
                    head: &head,
                    base: &base,
                };
                let reviewer = (&reviewer, &agent);
                let commits = (commits, parts.as_deref());
                match asked {
                    Asked::New => {
                        store::ask(tx, &reviewed, &target, reviewer, commits, now).map(Some)
                    }
                    Asked::Woken { untold } => {
                        let id = store::wake(tx, &reviewed, &target, reviewer, commits, now)?;
                        if let Some(id) = id {
                            store::set_untold(tx, id, untold);
                        }
                        Ok(id)
                    }
                }
            })
            .await
    }

    /// What the reviewer of `subject` in `reviewer` is told of review `id`,
    /// with the findings of the `earlier` reviews, following `terms`: of
    /// each commit the request recorded a review of, under
    /// `unit = "commit"`.
    async fn task(
        &self,
        id: ReviewId,
        subject: &Subject,
        reviewer: &Workspace,
        earlier: &[Review],
        terms: Terms,
    ) -> Result<String> {
        let records = self.records.clone();
        let (review, parts) = (self.store)
            .read(move |db| {
                let review = store::selector(db.state(), id)
                    .with_context(|| format!("review {id} does not exist"))?;
                Ok((review, store::series_of(db, &*records, id)?))
            })
            .await?;
        let asked = task::Asked {
            review,
            subject,
            reviewer,
            parts: &parts,
        };
        Ok(task::message(&asked, earlier, terms.check_after))
    }
}

/// What a request's settings decide of its review: the round from which
/// it asks about the design, none when that is off, and what one review
/// covers.
#[derive(Debug, Clone, Copy)]
struct Terms {
    check_after: Option<NonZeroU32>,
    unit: ReviewUnit,
}

/// The commits of `subject` the reviewer in `reviewer` reviews one by one,
/// as `terms` and the `earlier` reviews of `reviewed` decide, which its
/// gates read; none to review the change as a whole.
async fn commits_to_review(
    subject: &Subject,
    (reviewed, reviewer): (&Workspace, &Workspace),
    terms: Terms,
    earlier: &[Review],
) -> Result<Option<Vec<SeriesCommit>>> {
    let commits = (&subject.base, &subject.head);
    let series = series::by_commit(&reviewer.path, commits, terms.unit).await?;
    let series = series.filter(|series| series::splits(series));
    Ok(series.map(|series| commits::to_review(series, (earlier, &reviewed.id))))
}

/// The reviewer a request records its review for.
#[derive(Debug, Clone, Copy)]
enum Asked {
    /// A new one, which its start tells of the review.
    New,
    /// One it wakes, `untold` until its message tells it.
    Woken { untold: bool },
}

/// The settings that decide `subject`'s review: its workspace's, or its
/// repository's for a PR without one.
async fn subject_settings(daemon: &dyn Daemon, subject: &Subject) -> Result<Effective> {
    let settings = daemon.settings();
    match &subject.reviewed {
        Some(workspace) => settings.settings(workspace).await,
        None => settings.repository_settings(&subject.repository).await,
    }
}

/// Whether the space of the reviewer `found` names still exists, where
/// `caller`'s scope reaches it.
async fn is_live(
    daemon: &dyn Daemon,
    caller: &Caller,
    found: Option<&select::ReviewerRow>,
) -> Result<bool> {
    let Some(row) = found else {
        return Ok(false);
    };
    if daemon.spaces().space(&row.reviewer).await.is_err() {
        return Ok(false);
    }
    // A PR's reviewer may lie outside a scoped caller's scope, which
    // never wakes or moves it.
    daemon.scope().controls(caller, &row.reviewer).await
}

/// The space a new reviewer of `subject` goes below: the workspace whose
/// work it reviews, else for a PR without one the space of a `caller` whose
/// scope ends there, so the reviewer stays in its scope, or the top.
fn reviewer_parent(subject: &Subject, caller: &Caller) -> SpaceId {
    match &subject.reviewed {
        Some(workspace) => workspace.id.clone(),
        None if caller.controls_every_space() => SpaceId::root(),
        None => caller.space_id.clone(),
    }
}

/// The agent that reviews: the one a request names, else `[review] agent`,
/// else `agents.default`.
fn reviewer_agent(asked: Option<Agent>, settings: &Effective) -> Result<Agent> {
    (asked.or_else(|| settings.review.agent.clone()))
        .or_else(|| settings.agents.default.clone())
        .context(
            "no reviewer: name its agent with --agent, or set [review] agent or agents.default",
        )
}

/// What `target` asks to review, as `caller` reads it: a workspace's
/// committed HEAD, a chat's one linked PR, or a PR.
async fn subject(daemon: &dyn Daemon, caller: &Caller, target: &RequestTarget) -> Result<Subject> {
    let (context, item) = match target {
        RequestTarget::Space { space } => {
            let space = daemon.spaces().selected_space(space).await?;
            if let Some(workspace) = space.to_workspace() {
                return workspace_subject(daemon, workspace.clone()).await;
            }
            let url = match space.links.prs.as_slice() {
                [pr] => pr.url.clone(),
                [] => bail!("{} links no PR to review; name one", space.name),
                _ => bail!("{} links several PRs; name the one to review", space.name),
            };
            (ItemContext::space(SpaceSelector::id(&space.id)), url.into())
        }
        RequestTarget::Pr { context, item } => (context.clone(), item.clone()),
    };
    let (repository, pull) = daemon.pulls().read_pull(caller, &context, &item).await?;
    let reviewed = daemon.spaces().pull_owner(&repository, &pull).await?;
    if let Some(owner) = &reviewed {
        ensure!(
            daemon.scope().controls(caller, &owner.id).await?,
            "{} owns {}, which your scope does not reach; ask its coordinator for its review",
            owner.name,
            pull.number.selector()
        );
    }
    let fetched = daemon.reviewer_spaces().fetch_pull(&repository, &pull);
    let (head, base) = fetched.await?;
    Ok(Subject {
        repository,
        reviewed,
        pull: Some(pull),
        head,
        base,
    })
}

/// A review of `workspace`'s committed HEAD against its diff base.
async fn workspace_subject(daemon: &dyn Daemon, workspace: Workspace) -> Result<Subject> {
    let head = daemon.worktrees().head(&workspace).await?;
    let base = daemon.worktrees().diff_base(&workspace.id).await?;
    Ok(Subject {
        repository: workspace.repository_id().clone(),
        reviewed: Some(workspace),
        pull: None,
        head,
        base,
    })
}

#[cfg(test)]
mod tests;
