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

mod attested;

pub(crate) use attested::Attested;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Gate {
    Pr,
    Ready,
    Merge,
}

impl Reviews {
    pub async fn pull_reviewer(
        &self,
        daemon: &dyn Daemon,
        url: &ItemRef,
    ) -> Result<Option<Workspace>> {
        let rows = store::by_top_level_reviewers(&self.store.state(), &*self.records);
        let Some(row) = store::select::of_pull(&rows, url) else {
            return Ok(None);
        };
        Ok(daemon.spaces().workspace_by_id(&row.reviewer).await.ok())
    }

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

    async fn ensure_attested(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
        gate: Gate,
        (head, unit): (&CommitId, ReviewUnit),
    ) -> Result<()> {
        let reviews = self.oldest_first(workspace).await?;
        let base = series_start(daemon, workspace, &reviews, head).await?;
        let inputs = attested::Inputs {
            head: head.clone(),
            base,
            unit,
            reviews,
        };
        let refusal = match self.attested.recall(&workspace.id, gate, &inputs) {
            Some(refusal) => refusal,
            None => {
                let refusal = attestation_refusal(&workspace.path, gate, &inputs).await?;
                let id = workspace.id.clone();
                (self.attested).remember(id, gate, inputs, refusal.clone());
                refusal
            }
        };
        match refusal {
            None => Ok(()),
            Some(refusal) => bail!(refusal),
        }
    }

    pub(crate) async fn oldest_first(&self, workspace: &Workspace) -> Result<Vec<Review>> {
        let (id, records) = (workspace.id.clone(), self.records.clone());
        let mut reviews = (self.store)
            .read(move |db| store::list(db, &*records, std::slice::from_ref(&id)))
            .await?;
        reviews.reverse();
        Ok(reviews)
    }
}

/// Why the reviews leave `inputs.head` unattested, if they do.
async fn attestation_refusal(
    worktree: &Path,
    gate: Gate,
    inputs: &attested::Inputs,
) -> Result<Option<String>> {
    let (head, reviews) = (&inputs.head, &inputs.reviews);
    let commits = (&inputs.base, head);
    let whole = whole_attesting(worktree, commits, reviews).await?;
    let series = series::by_commit(worktree, commits, inputs.unit).await?;
    let unattested = unattested((head, series.as_deref()), &whole, reviews);
    Ok(unattested.map(|(attestation, commit)| refusal(attestation, gate, commit)))
}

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

/// A PR reviewed without a workspace starts from its base, which the
/// reviewer's own workspace, at `head`, does not know.
fn series_base<'a>(reviews: &'a [Review], head: &CommitId) -> Option<&'a CommitId> {
    (reviews.iter().rev()).find_map(|review| match &review.part {
        Some(part) => (part.series == *head).then_some(&part.base),
        None => review
            .base
            .as_ref()
            .filter(|_| review.head.as_ref() == Some(head)),
    })
}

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

/// A merge reads the settings of the repository it merges into, which no
/// branch's own config file turns off.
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

fn influence(review: &Review) -> String {
    let influenced = review.influenced().unwrap_or_default();
    format!("{} had {influenced}", review.selector())
}

fn unresolved(review: &Review, head: &CommitId) -> String {
    let resolves = match review.author {
        Author::Reviewer { .. } => "has unresolved findings; resolve each with shoal resolve",
        Author::User | Author::Space { .. } => "has unresolved comments, which its writer resolves",
        Author::Forge { .. } => {
            "has unresolved comments from the forge, which settle as their forge threads do or \
             as you resolve them"
        }
    };
    let mut text = format!("{} of {} {resolves}:", review.selector(), head.short());
    for thread in review.unresolved() {
        let _ = write!(text, "\n  {}", thread.finding_line());
    }
    text
}

#[cfg(test)]
mod tests;
