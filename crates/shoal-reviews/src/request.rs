use std::num::NonZeroU32;
use std::path::PathBuf;

use anyhow::{Context as _, Result, bail, ensure};
use shoal_core::agent_tiers::avoidable_parent;
use shoal_daemon_base::callers::{Caller, Requester as _};
use shoal_daemon_base::claims::{ClaimKind, Wanted};
use shoal_daemon_base::gates::REVIEW_WAIT;
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    alerts::AlertKind,
    protocol::ItemContext,
    reach::Question,
    reviews::{RequestTarget, ReviewRequest},
    space_names::{SpaceName, SpaceSelector},
    time::UnixTime,
};
use shoal_refs::CommitId;

use crate::{
    Reviews,
    agent::{Agent, ModelChoice},
    config::{Effective, repo::ReviewUnit},
    daemon::{Daemon, NewReviewer, ReviewerMove},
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

use plan::{Plan, Presence};

pub struct Requested {
    pub review: Review,
    /// The caller launches this start.
    pub start: Option<ReviewerStart>,
}

pub struct ReviewerStart {
    pub space: SpaceId,
    /// None for the queue to choose from the review mode's agent tiers.
    pub agent: Option<Agent>,
    pub model: ModelChoice,
    pub task: String,
}

/// What a reviewer's agent runs.
struct Runs<'a> {
    /// The agent the review names until its reviewer has one.
    expected: Agent,
    /// The agent a start names, none for the queue to choose.
    named: Option<Agent>,
    model: &'a ModelChoice,
}

impl<'a> Runs<'a> {
    /// The reviewer `found` among `rows`, as `request` asks for it.
    fn resumed(
        rows: &[select::ReviewerRow],
        found: &select::ReviewerRow,
        request: &'a ReviewRequest,
    ) -> Self {
        Self {
            expected: found.agent.clone(),
            named: select::resumed_agent(rows, found, request.agent.as_ref()),
            model: &request.model,
        }
    }
}

struct Subject {
    repository: RepositoryId,
    /// The repository's checkout, which reads the reviewed commits before
    /// a new reviewer's worktree exists.
    checkout: PathBuf,
    reviewed: Option<Workspace>,
    pull: Option<PullRequest>,
    head: CommitId,
    base: CommitId,
}

impl Subject {
    fn target(&self, publish: bool) -> ReviewTarget {
        match &self.pull {
            None => ReviewTarget::Workspace,
            Some(pull) => ReviewTarget::Pr {
                url: pull.url.clone(),
                head: pull.head.clone(),
                base: pull.base.clone(),
                publish,
            },
        }
    }

    fn top_level_pull(&self) -> Option<&ItemRef> {
        match self.reviewed {
            Some(_) => None,
            None => self.pull.as_ref().map(|pull| &pull.url),
        }
    }

    fn claim_subject(&self) -> String {
        match (&self.reviewed, &self.pull) {
            (Some(workspace), _) => workspace.id.to_string(),
            (None, Some(pull)) => pull.url.to_string(),
            (None, None) => self.head.to_string(),
        }
    }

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
        let _claim = tokio::time::timeout(REVIEW_WAIT, self.claims.take(wanted))
            .await
            .with_context(|| {
                let seconds = REVIEW_WAIT.as_secs();
                format!("waited {seconds} seconds for another review request for this work to finish. Check shoal review ls before retrying")
            })??;
        let settings = subject_settings(daemon, &subject).await?;
        let target = subject.target(request.publish);
        let terms = Terms {
            check_after: NonZeroU32::new(settings.review.design_check_after),
            unit: settings.review.unit,
        };
        let rows = self.reviewer_rows(&subject).await?;
        let found = select::reviewer_of(&rows, request.agent.as_ref(), subject.top_level_pull());
        let presence = presence(daemon, caller, found).await?;
        match plan::plan(found, presence, request.fresh, &subject.head)? {
            Plan::Reviewing { review } => {
                let row = found.context("a pending review without its reviewer")?;
                let runs = Runs::resumed(&rows, row, &request);
                let start = self
                    .resume(daemon, review, row, &subject, (runs, terms))
                    .await?;
                return Ok(Requested {
                    review: self.review(daemon, review).await?,
                    start,
                });
            }
            Plan::Wake { reviewer } => {
                let row = found.context("a woken reviewer without its reviews")?;
                let space = daemon.spaces().workspace_by_id(&reviewer).await?;
                let reviewer = (&space, Runs::resumed(&rows, row, &request));
                let woken = self.wake(daemon, &subject, &target, reviewer, terms);
                if let Some(requested) = woken.await? {
                    return Ok(requested);
                }
            }
            Plan::Start => {}
        }
        let parent = reviewer_parent(&subject, caller);
        let above = match parent.clone().unless_root() {
            Some(parent) => daemon.spaces().space(&parent).await?.agent,
            None => None,
        };
        let runs = Runs {
            expected: expected_agent(&request, &settings, above.as_ref())?,
            named: request.agent,
            model: &request.model,
        };
        (self.start(daemon, &subject, &target, parent, runs, terms)).await
    }

    async fn reviewer_rows(&self, subject: &Subject) -> Result<Vec<select::ReviewerRow>> {
        let reviewed = subject
            .reviewed
            .as_ref()
            .map(|workspace| workspace.id.clone());
        let state = self.store.state();
        Ok(match &reviewed {
            Some(workspace) => store::by_reviewers(&state, &*self.records, workspace),
            None => store::by_top_level_reviewers(&state, &*self.records),
        })
    }

    /// The review is recorded, then the workspace moves to the commit, then
    /// the reviewer is told, so [`Self::resume`] finishes what a crash cut
    /// short. None when anyone but the user influenced the reviewer since
    /// the request found it, or a creation of its worktree began since, for a
    /// new reviewer to take the review.
    async fn wake(
        &self,
        daemon: &dyn Daemon,
        subject: &Subject,
        target: &ReviewTarget,
        (space, runs): (&Workspace, Runs<'_>),
        terms: Terms,
    ) -> Result<Option<Requested>> {
        let reviewed = subject.reviewed.as_ref().unwrap_or(space);
        let earlier = self.earlier(daemon, subject, space).await?;
        let parts = commits_to_review(subject, reviewed, terms, &earlier).await?;
        let starts = space.agent.is_none();
        let asked = (reviewed, space, parts.as_deref());
        let woken = Asked::Woken { untold: !starts };
        let recorded = self.record_request(subject, target, asked, (&runs.expected, woken));
        let Some(id) = recorded.await? else {
            return Ok(None);
        };
        let moved = daemon
            .reviewer_spaces()
            .move_reviewer(&space.id, &subject.head);
        match moved.await {
            Ok(ReviewerMove::Moved) => {}
            Ok(ReviewerMove::Creating) => {
                self.drop_request(id).await?;
                return Ok(None);
            }
            Err(error) => {
                self.drop_request(id).await?;
                return Err(error);
            }
        }
        let task = self.task(id, subject, space, &earlier, terms).await?;
        let start = match starts {
            true => Some(ReviewerStart {
                task,
                space: space.id.clone(),
                agent: runs.named,
                model: runs.model.clone(),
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

    /// A request cut short, as by a failed launch or a crash, may have left
    /// the hand-over undone.
    async fn resume(
        &self,
        daemon: &dyn Daemon,
        id: ReviewId,
        row: &select::ReviewerRow,
        subject: &Subject,
        (runs, terms): (Runs<'_>, Terms),
    ) -> Result<Option<ReviewerStart>> {
        let space = daemon.spaces().workspace_by_id(&row.reviewer).await?;
        let earlier = self.earlier(daemon, subject, &space).await?;
        let task = self.task(id, subject, &space, &earlier, terms).await?;
        if space.agent.is_none() {
            return Ok(Some(ReviewerStart {
                task,
                space: space.id,
                agent: runs.named,
                model: runs.model.clone(),
            }));
        }
        let untold = store::untold(&self.store.state(), id);
        if !untold {
            return Ok(None);
        }
        // A creation under way leaves the review untold, for the next
        // request to tell once the worktree can move.
        let moved = daemon
            .reviewer_spaces()
            .move_reviewer(&space.id, &subject.head);
        if moved.await? == ReviewerMove::Moved {
            self.tell(daemon, id, &space.id, task).await?;
        }
        Ok(None)
    }

    /// Records that the reviewer was told only once it was.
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
            .message(space, AlertKind::ReviewRequested, task)
            .await?;
        (self.store)
            .write(move |tx| {
                store::set_untold(tx, id, false);
                Ok(())
            })
            .await
    }

    async fn start(
        &self,
        daemon: &dyn Daemon,
        subject: &Subject,
        target: &ReviewTarget,
        parent: SpaceId,
        runs: Runs<'_>,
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
        let parts = commits_to_review(subject, reviewed, terms, &earlier).await?;
        let asked = (reviewed, &space, parts.as_deref());
        let id = (self.record_request(subject, target, asked, (&runs.expected, Asked::New)))
            .await?
            .context("a new reviewer's review is recorded")?;
        let start = ReviewerStart {
            task: self.task(id, subject, &space, &earlier, terms).await?,
            space: space.id,
            agent: runs.named,
            model: runs.model.clone(),
        };
        Ok(Requested {
            review: self.review(daemon, id).await?,
            start: Some(start),
        })
    }

    async fn earlier(
        &self,
        daemon: &dyn Daemon,
        subject: &Subject,
        space: &Workspace,
    ) -> Result<Vec<Review>> {
        let workspaces = match (&subject.reviewed, subject.top_level_pull()) {
            (Some(workspace), _) => vec![workspace.id.clone()],
            (None, Some(pull)) => {
                let rows = store::by_top_level_reviewers(&self.store.state(), &*self.records);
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

    pub async fn drop_request(&self, id: ReviewId) -> Result<()> {
        let (records, now) = (self.records.clone(), UnixTime::now());
        let cancelled = (self.store)
            .write(move |tx| store::cancel(tx, &*records, id, None, now))
            .await?;
        store::ensure_moved(cancelled)
    }

    /// Returns the first review of `parts`, and none for a woken reviewer
    /// that anyone but the user influenced meanwhile.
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

#[derive(Debug, Clone, Copy)]
struct Terms {
    check_after: Option<NonZeroU32>,
    unit: ReviewUnit,
}

async fn commits_to_review(
    subject: &Subject,
    reviewed: &Workspace,
    terms: Terms,
    earlier: &[Review],
) -> Result<Option<Vec<SeriesCommit>>> {
    let commits = (&subject.base, &subject.head);
    let series = series::by_commit(&subject.checkout, commits, terms.unit).await?;
    let series = series.filter(|series| series::splits(series));
    Ok(series.map(|series| commits::to_review(series, (earlier, &reviewed.id))))
}

#[derive(Debug, Clone, Copy)]
enum Asked {
    New,
    Woken { untold: bool },
}

async fn subject_settings(daemon: &dyn Daemon, subject: &Subject) -> Result<Effective> {
    let settings = daemon.settings();
    match &subject.reviewed {
        Some(workspace) => settings.settings(workspace).await,
        None => settings.repository_settings(&subject.repository).await,
    }
}

async fn presence(
    daemon: &dyn Daemon,
    caller: &Caller,
    found: Option<&select::ReviewerRow>,
) -> Result<Presence> {
    let Some(row) = found else {
        return Ok(Presence::Absent);
    };
    if daemon.spaces().space(&row.reviewer).await.is_err() {
        return Ok(Presence::Absent);
    }
    // A PR's reviewer may lie outside a scoped caller's scope, which
    // never wakes or moves it.
    let scope = daemon.scope();
    if !scope
        .reaches(caller, &row.reviewer, Question::Control)
        .await?
    {
        return Ok(Presence::Absent);
    }
    Ok(
        match daemon.reviewer_spaces().creating(&row.reviewer).await? {
            true => Presence::Creating,
            false => Presence::Present,
        },
    )
}

/// A reviewer of a PR without a workspace goes below a scoped caller's
/// space, so the reviewer stays in its scope.
fn reviewer_parent(subject: &Subject, caller: &Caller) -> SpaceId {
    match &subject.reviewed {
        Some(workspace) => workspace.id.clone(),
        None if caller.controls_every_space() => SpaceId::root(),
        None => caller.space_id.clone(),
    }
}

/// The agent a new reviewer is expected to run: the one asked for, else the
/// best profile of the review mode's agent tiers below a space that runs
/// `above`, which the queue chooses again before it starts.
fn expected_agent(
    request: &ReviewRequest,
    settings: &Effective,
    above: Option<&Agent>,
) -> Result<Agent> {
    let review = shoal_protocol::config::modes::ModeName::REVIEW;
    let above = avoidable_parent(above, request.model.model.as_deref());
    let tiers = (settings.agent_choice(&review, &request.agent_settings, above)).tiers;
    let expected = (request.agent.as_ref()).or_else(|| tiers.agents().next());
    expected.cloned().context(
        "no reviewer: name its agent with --agent, or set agents.ranking or agents.default",
    )
}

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
            daemon
                .scope()
                .reaches(caller, &owner.id, Question::Control)
                .await?,
            "{} owns {}, which your scope does not reach; ask its coordinator for its review",
            owner.name,
            pull.number.selector()
        );
    }
    let fetched = daemon.reviewer_spaces().fetch_pull(&repository, &pull);
    let (head, base) = fetched.await?;
    let checkout = checkout(daemon, &repository).await?;
    Ok(Subject {
        repository,
        checkout,
        reviewed,
        pull: Some(pull),
        head,
        base,
    })
}

async fn workspace_subject(daemon: &dyn Daemon, workspace: Workspace) -> Result<Subject> {
    let head = daemon.worktrees().head(&workspace).await?;
    let base = daemon.worktrees().diff_base(&workspace.id).await?;
    let checkout = checkout(daemon, workspace.repository_id()).await?;
    Ok(Subject {
        checkout,
        repository: workspace.repository_id().clone(),
        reviewed: Some(workspace),
        pull: None,
        head,
        base,
    })
}

async fn checkout(daemon: &dyn Daemon, repository: &RepositoryId) -> Result<PathBuf> {
    let selector = repository.into();
    Ok(daemon
        .repositories()
        .select_repository(selector)
        .await?
        .path)
}

#[cfg(test)]
mod tests;
