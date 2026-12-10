//! The review gates that `[review] require_for_pr`, `require_for_ready` and
//! `require_for_merge` set, as `docs/design/permissions.md` describes them.
use shoal_refs::CommitId;
use std::fmt::Write as _;

use anyhow::{Result, bail};

use crate::{
    Reviews,
    attestation::{Attestation, attest},
    config::Effective,
    daemon::Daemon,
    forge::items::reference::ItemRef,
    model::Workspace,
    reviews::{Author, Review},
    store,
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
        let rows = self.store.read(store::by_top_level_reviewers).await?;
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
        self.check_reviewed(workspace, gate, head).await
    }

    /// Refuse unless the reviews of `head`, the commit a command acts on,
    /// attest it, saying what is missing.
    pub async fn check_reviewed(
        &self,
        workspace: &Workspace,
        gate: Gate,
        head: &CommitId,
    ) -> Result<()> {
        let (id, at) = (workspace.id.clone(), head.to_owned());
        let records = self.records.clone();
        let reviews = self
            .store
            .read(move |db| store::at_commit(db, &*records, &id, &at))
            .await?;
        match attest(&reviews) {
            Attestation::Success(_) => Ok(()),
            refused => bail!(refusal(refused, gate, head)),
        }
    }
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
            "{command} waits for review {} of {}, which its reviewer still writes; wait for it \
             with shoal watch review {}",
            review.id,
            head.short(),
            review.id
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
    format!("review {} had {influenced}", review.id)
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
    let mut text = format!("review {} of {} {resolves}:", review.id, head.short());
    for thread in review.unresolved() {
        let _ = write!(text, "\n  {}", thread.finding_line());
    }
    text
}

#[cfg(test)]
mod tests;
