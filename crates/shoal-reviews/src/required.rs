//! The review gates that `[review] require_for_pr`, `require_for_ready` and
//! `require_for_merge` set, as `docs/design/permissions.md` describes them.
use shoal_refs::CommitId;
use std::fmt::Write as _;
use std::path::Path;

use anyhow::{Result, bail};

use crate::{
    Reviews,
    attestation::{Attestation, attest, attest_series, may_carry_over},
    config::{Effective, repo::ReviewUnit},
    daemon::Daemon,
    forge::items::reference::ItemRef,
    git::{self, series::SeriesCommit},
    model::Workspace,
    reviews::{Author, Review},
    series, store,
};
use shoal_daemon_base::callers::{Caller, Requester};

/// What a gate guards.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gate {
    /// `shoal pr open` of a new PR.
    Pr,
    /// `shoal ready`.
    Ready,
    /// `shoal merge`.
    Merge,
}

impl Reviews {
    /// The workspace of the newest reviewer of the PR `url` that no
    /// workspace owns, which keeps its reviews; none without one.
    pub async fn pull_reviewer(
        &self,
        daemon: &dyn Daemon,
        url: &ItemRef,
    ) -> Result<Option<Workspace>> {
        let rows = store::by_top_level_reviewers(&self.store.state());
        let Some(row) = store::select::of_pull(&rows, url) else {
            return Ok(None);
        };
        Ok(daemon.spaces().workspace_by_id(&row.reviewer).await.ok())
    }

    /// Refuse `caller`, where the setting for `gate` holds it, as
    /// [`Self::check_reviewed`] does.
    pub async fn check(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
        gate: Gate,
        head: &CommitId,
        caller: &Caller,
    ) -> Result<()> {
        let settings = gate_settings(daemon, workspace, gate).await?;
        if !gate.holds(&settings, caller) {
            return Ok(());
        }
        let unit = settings.review.unit;
        self.ensure_attested(daemon, workspace, gate, (head, unit))
            .await
    }

    /// Refuse unless the reviews of `head`, the commit a command acts on,
    /// attest it, saying what is missing.
    pub async fn check_reviewed(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
        gate: Gate,
        head: &CommitId,
    ) -> Result<()> {
        let unit = gate_settings(daemon, workspace, gate).await?.review.unit;
        self.ensure_attested(daemon, workspace, gate, (head, unit))
            .await
    }

    /// Refuse unless the reviews of `workspace` attest `head`, as a whole or
    /// under `unit = "commit"` commit by commit, saying what is missing.
    async fn ensure_attested(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
        gate: Gate,
        (head, unit): (&CommitId, ReviewUnit),
    ) -> Result<()> {
        let reviews = self.oldest_first(workspace).await?;
        let base = series_start(daemon, workspace, &reviews, head).await?;
        let commits = (&base, head);
        let whole = whole_attesting(&workspace.path, commits, &reviews).await?;
        let series = series::by_commit(&workspace.path, commits, unit).await?;
        match unattested((head, series.as_deref()), &whole, &reviews) {
            None => Ok(()),
            Some((attestation, commit)) => bail!(refusal(attestation, gate, commit)),
        }
    }

    /// The reviews of `workspace`, oldest first.
    pub(crate) async fn oldest_first(&self, workspace: &Workspace) -> Result<Vec<Review>> {
        let (id, records) = (workspace.id.clone(), self.records.clone());
        let mut reviews = (self.store)
            .read(move |db| store::list(db, &*records, std::slice::from_ref(&id)))
            .await?;
        reviews.reverse();
        Ok(reviews)
    }
}

/// The commit the series of `workspace` that ends at `head` starts from:
/// the one [`series_base`] finds among its `reviews`, else its diff base.
pub(crate) async fn series_start(
    daemon: &dyn Daemon,
    workspace: &Workspace,
    reviews: &[Review],
    head: &CommitId,
) -> Result<CommitId> {
    match series_base(reviews, head) {
        Some(base) => Ok(base.clone()),
        None => daemon.worktrees().diff_base(&workspace.id).await,
    }
}

/// The commit the series that ends at `head` starts from, as the newest
/// request of its commits, or of `head` as a whole, among `reviews`
/// recorded it: a PR reviewed without a workspace starts from its base,
/// which the reviewer's own workspace, at `head`, does not know.
fn series_base<'a>(reviews: &'a [Review], head: &CommitId) -> Option<&'a CommitId> {
    (reviews.iter().rev()).find_map(|review| match &review.part {
        Some(part) => (part.series == *head).then_some(&part.base),
        None => review
            .base
            .as_ref()
            .filter(|_| review.head.as_ref() == Some(head)),
    })
}

/// What leaves `head` unattested, with the commit it names: of the commits
/// of `series` when they are reviewed one by one, the first that `whole`,
/// the reviews of the change as a whole, and `reviews`, the workspace's,
/// leave unattested; else what `whole` attests of `head`. None once they
/// attest it.
fn unattested<'a>(
    (head, series): (&'a CommitId, Option<&'a [SeriesCommit]>),
    whole: &[&'a Review],
    reviews: &'a [Review],
) -> Option<(Attestation<'a>, &'a CommitId)> {
    match series {
        Some(series) => attest_series(series, whole, reviews)
            .map(|unattested| (unattested.attestation, &unattested.commit.commit)),
        None => match attest(whole.iter().copied()) {
            Attestation::Success(_) => None,
            unattested => Some((unattested, head)),
        },
    }
}

/// The reviews among `reviews`, oldest first, that decide what Shoal
/// attests of the change from `base` to `head` as a whole: those of `head`
/// as a whole, and when none of them decides it, the earlier reviews that
/// would attest a series of commits `head` only replays, such as after a
/// rebase, in the repository of `worktree`.
pub(crate) async fn whole_attesting<'a>(
    worktree: &Path,
    (base, head): (&CommitId, &CommitId),
    reviews: &'a [Review],
) -> Result<Vec<&'a Review>> {
    let whole = |review: &&Review| review.part.is_none();
    let mut attesting: Vec<&Review> = (reviews.iter())
        .filter(whole)
        .filter(|review| review.head.as_ref() == Some(head))
        .collect();
    let earlier: Vec<&Review> = (reviews.iter())
        .filter(whole)
        .filter(|review| may_carry_over(review, head))
        .collect();
    let decided = !matches!(
        attest(attesting.iter().copied()),
        Attestation::Unattested { .. }
    );
    if earlier.is_empty() || decided {
        return Ok(attesting);
    }
    attesting.extend(replayed(worktree, (base, head), earlier).await?);
    Ok(attesting)
}

/// Those of `earlier` whose series of commits the series from `base` to
/// `head` replays change for change, in the repository of `worktree`.
async fn replayed<'a>(
    worktree: &Path,
    (base, head): (&CommitId, &CommitId),
    earlier: Vec<&'a Review>,
) -> Result<Vec<&'a Review>> {
    let Some(series) = git::series::patch_ids(worktree, base, head).await? else {
        return Ok(Vec::new());
    };
    let mut replayed = Vec::new();
    for review in earlier {
        let (Some(reviewed), Some(reviewed_base)) = (&review.head, &review.base) else {
            continue;
        };
        // Git prunes a head a rebase left once its reflog expires; that
        // series is no longer one `head` can be shown to replay.
        let ids = git::series::patch_ids(worktree, reviewed_base, reviewed).await;
        if ids.ok().flatten().as_ref() == Some(&series) {
            replayed.push(review);
        }
    }
    Ok(replayed)
}

impl Gate {
    /// Whether `settings` hold `caller` to the gate.
    pub fn holds(self, settings: &Effective, caller: &Caller) -> bool {
        let required = match self {
            Self::Pr => settings.review.require_for_pr,
            Self::Ready => settings.review.require_for_ready,
            Self::Merge => settings.review.require_for_merge,
        };
        required.holds(caller.actor())
    }

    fn command(self) -> &'static str {
        match self {
            Self::Pr => "opening a PR",
            Self::Ready => "marking work ready",
            Self::Merge => "merging",
        }
    }
}

/// The settings that decide `gate` for `workspace`: its own, except for a
/// merge those of the repository it merges into, which no branch's own
/// config file turns off.
async fn gate_settings(
    daemon: &dyn Daemon,
    workspace: &Workspace,
    gate: Gate,
) -> Result<Effective> {
    match gate {
        Gate::Merge => {
            daemon
                .settings()
                .repository_settings(workspace.repository_id())
                .await
        }
        Gate::Pr | Gate::Ready => daemon.settings().settings(workspace).await,
    }
}

/// Why `gate` refuses `head`, which `attestation` leaves unattested, naming
/// what to do.
fn refusal(attestation: Attestation<'_>, gate: Gate, head: &CommitId) -> String {
    let command = gate.command();
    match attestation {
        Attestation::Failure(review) => unresolved(review, head),
        Attestation::Pending(review) => format!(
            "{command} waits for {} of {}, which its reviewer still writes; wait for it with \
             shoal watch {}",
            review.selector(),
            head.short(),
            review.selector()
        ),
        Attestation::Unattested {
            influenced: Some(review),
        } => format!(
            "{command} needs a review of {} that nobody but the user influenced: {}; ask a new \
             reviewer for one with shoal review request",
            head.short(),
            influence(review)
        ),
        Attestation::Success(_) | Attestation::Unattested { influenced: None } => format!(
            "{command} needs a finished review of {} first; ask for one with shoal review request",
            head.short()
        ),
    }
}

/// How the reviewer of `review` was influenced, naming the review.
fn influence(review: &Review) -> String {
    let influenced = review.influenced().unwrap_or_default();
    format!("{} had {influenced}", review.selector())
}

/// The refusal for a review of `head` whose threads are not all resolved,
/// listing them with who resolves them.
fn unresolved(review: &Review, head: &CommitId) -> String {
    let resolves = match review.author {
        Author::Reviewer { .. } => {
            "has unresolved findings; resolve each with shoal thread resolve"
        }
        Author::User | Author::Space { .. } => "has unresolved comments, which its writer resolves",
    };
    let mut text = format!("{} of {} {resolves}:", review.selector(), head.short());
    for thread in review.unresolved() {
        let _ = write!(text, "\n  {}", thread.finding_line());
    }
    text
}

#[cfg(test)]
mod tests;
