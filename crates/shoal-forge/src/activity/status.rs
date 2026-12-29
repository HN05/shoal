use std::collections::BTreeMap;

use anyhow::{Result, bail};

use crate::{ci::approval::ApprovalRequests, transport::account::Account, updates::Snapshot};
use shoal_forge_types::{
    ForgeRepo,
    activity::{
        status::{PrStatus, ReviewState, StatusRead},
        view::SubmittedReviewState,
    },
    backends::ForgeKind,
    items::reference::ItemRef,
    numbers::PullNumber,
};

#[shoal_forge_derive::forwarded(ForgeKind, dispatch)]
pub(crate) trait Statuses {
    async fn pr_status(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        number: PullNumber,
        pull: &ItemRef,
    ) -> Result<PrStatus>;
}

#[shoal_forge_derive::extension(pub(crate) StatusRecords)]
impl PrStatus {
    pub(crate) fn record_snapshot(&mut self, snapshot: Snapshot) {
        for (source, error) in &snapshot.errors {
            self.fail(
                StatusRead::Checks,
                format!("{source} lookup failed: {error}"),
            );
        }
        if let Some(limit) = &snapshot.limited {
            self.fail(StatusRead::Checks, format!("CI lookup failed: {limit}"));
        }
        self.merge_conflicts = snapshot.conflict;
        self.checks = snapshot.check_results();
        self.head = snapshot.head;
    }

    pub(crate) fn record_reviews(&mut self, reviews: Result<Vec<(String, Verdict)>>) {
        match reviews {
            Ok(reviews) => self.review = Some(summarize(reviews)),
            Err(error) => self.fail(
                StatusRead::Reviews,
                format!("reviews lookup failed: {error:#}"),
            ),
        }
    }
}

#[shoal_forge_derive::extension(pub StatusRequests, pub(crate) StatusSteps)]
impl ForgeRepo {
    pub async fn pr_status(
        &self,
        account: &Account,
        pull: &shoal_forge_types::items::reference::ItemRef,
    ) -> PrStatus {
        let result = async {
            pull.belongs_to(self)?;
            let number = pull.pull()?;
            self.kind().pr_status(self, account, number, pull).await
        }
        .await;
        let mut status = result.unwrap_or_else(|error| PrStatus::failed(pull.clone(), &error));
        self.record_waiting_runs(account, &mut status).await;
        status
    }

    async fn record_waiting_runs(&self, account: &Account, status: &mut PrStatus) {
        let Some(head) = &status.head else {
            return;
        };
        match self.waiting_runs(account, head.as_str()).await {
            Ok(runs) => status.waiting_runs = runs,
            Err(error) => status.fail(
                StatusRead::Checks,
                format!("waiting CI runs lookup failed: {error:#}"),
            ),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Verdict {
    Approved,
    ChangesRequested,
    Commented,
}

impl From<Verdict> for SubmittedReviewState {
    fn from(verdict: Verdict) -> Self {
        match verdict {
            Verdict::Approved => Self::Approved,
            Verdict::ChangesRequested => Self::ChangesRequested,
            Verdict::Commented => Self::Commented,
        }
    }
}

pub(crate) fn summarize(reviews: impl IntoIterator<Item = (String, Verdict)>) -> ReviewState {
    let mut latest = BTreeMap::new();
    for (reviewer, verdict) in reviews {
        let entry = latest.entry(reviewer).or_insert(verdict);
        if verdict != Verdict::Commented {
            *entry = verdict;
        }
    }
    let verdicts = latest.into_values().collect::<Vec<_>>();
    if verdicts.contains(&Verdict::ChangesRequested) {
        ReviewState::ChangesRequested
    } else if verdicts.contains(&Verdict::Approved) {
        ReviewState::Approved
    } else if verdicts.is_empty() {
        ReviewState::Unreviewed
    } else {
        ReviewState::Commented
    }
}

/// Stale and dismissed reviews no longer describe the PR.
pub(crate) fn forgejo_reviews(reviews: &[serde_json::Value]) -> Result<Vec<(String, Verdict)>> {
    let mut verdicts = Vec::new();
    for review in reviews {
        let verdict = match review["state"].as_str() {
            Some("APPROVED") => Verdict::Approved,
            Some("REQUEST_CHANGES") => Verdict::ChangesRequested,
            Some("COMMENT") => Verdict::Commented,
            Some("PENDING" | "REQUEST_REVIEW") => continue,
            _ => bail!("unknown Forgejo review state"),
        };
        if review["stale"] == true || review["dismissed"] == true {
            continue;
        }
        let reviewer = review["user"]["login"].as_str().unwrap_or_default();
        verdicts.push((reviewer.to_owned(), verdict));
    }
    Ok(verdicts)
}

pub(crate) fn github_reviews(reviews: &[serde_json::Value]) -> Result<Vec<(String, Verdict)>> {
    let mut verdicts = Vec::new();
    for review in reviews {
        let verdict = match review["state"].as_str() {
            Some("APPROVED") => Verdict::Approved,
            Some("CHANGES_REQUESTED") => Verdict::ChangesRequested,
            Some("COMMENTED") => Verdict::Commented,
            Some("PENDING" | "DISMISSED") => continue,
            _ => bail!("unknown PR review state"),
        };
        let reviewer = review["user"]["login"].as_str().unwrap_or_default();
        verdicts.push((reviewer.to_owned(), verdict));
    }
    Ok(verdicts)
}

#[cfg(test)]
mod tests;
