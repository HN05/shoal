//! Reads a repository's queue from the forge and its Git refs into the
//! decision's snapshot.
use std::collections::BTreeMap;

use anyhow::{Context, Result};
use shoal_forge::{
    RepoRequests,
    ci::checks::CheckRequests,
    conventions::labels::history::LabelHistoryRequests,
    items::{item::ItemRequests, list::ListRequests},
};
use shoal_forge_types::{
    ci::{JobState, checks::CommitCheck},
    items::{
        item::{Current, ItemState},
        link::ItemKind,
        list::{Search, StateFilter},
    },
    numbers::PullNumber,
};
use shoal_protocol::time::UnixTime;
use shoal_refs::{CommitId, merge_queue_branch};

use crate::merge_queue::{
    driver::Round,
    queued::QueuedPr,
    record::{StoredRecord, record_ref},
    snapshot::{OwnChecks, PrState, QueueLabel, QueuePr, Snapshot},
};

/// The refs the snapshot read, which each push expects.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct QueueRefs {
    pub default_head: CommitId,
    pub queue_branch: Option<CommitId>,
    /// The commit of the record ref.
    pub record: Option<CommitId>,
}

pub(crate) struct Observed {
    pub snapshot: Snapshot,
    pub refs: QueueRefs,
    /// Each PR of the snapshot as the forge served it.
    pub pulls: BTreeMap<u64, Current>,
}

impl Round<'_> {
    /// Reads the queue's refs, every queued PR, every PR the record names
    /// and every finished PR that still carries the label. The snapshot holds
    /// no candidates yet.
    pub(crate) async fn observe(&self, queued: &[QueuedPr]) -> Result<Observed> {
        let numbers: Vec<u64> = queued.iter().map(|pr| pr.number).collect();
        let (refs, heads) = self.fetch_refs(&numbers).await?;
        let stored = match &refs.record {
            Some(record) => self.stored_record(record).await,
            None => None,
        };
        let recorded = stored.iter().flat_map(|stored| &stored.record.prs);
        let mut numbers = numbers;
        numbers.extend(
            recorded
                .map(|pr| pr.number)
                .filter(|number| !heads.contains_key(number)),
        );
        numbers.extend(self.finished_labelled().await?);
        numbers.sort_unstable();
        numbers.dedup();
        let mut pulls = BTreeMap::new();
        let mut prs = Vec::new();
        for number in numbers {
            let pull = self.read_pull(number).await?;
            let label = queued.iter().find(|pr| pr.number == number);
            if let Some(pr) = self.queue_pr(&pull, label).await? {
                prs.push(pr);
            }
            pulls.insert(number, pull);
        }
        self.fetch_heads(&pulls).await?;
        let record_landed = match &stored {
            Some(stored) => {
                let (tip, head) = (&stored.record.tip, &refs.default_head);
                shoal_git::contains(self.checkout, head, tip).await?
            }
            None => false,
        };
        let snapshot = Snapshot {
            default_branch: self.default_branch.clone(),
            default_head: refs.default_head.clone(),
            prs,
            queue_branch: refs.queue_branch.clone(),
            record: stored.map(|stored| stored.record),
            record_landed,
            candidates: Vec::new(),
        };
        Ok(Observed {
            snapshot,
            refs,
            pulls,
        })
    }

    /// Fetches the default branch, the queue branch, the record and the
    /// heads of `numbers` in one fetch, so the refs agree with each other.
    async fn fetch_refs(&self, numbers: &[u64]) -> Result<(QueueRefs, BTreeMap<u64, CommitId>)> {
        let default = shoal_git::local_ref(self.default_branch);
        let queue = shoal_git::local_ref(&merge_queue_branch(self.default_branch));
        let record = record_ref(self.default_branch);
        let pulls: Vec<(u64, String)> = (numbers.iter())
            .filter_map(|&number| {
                Some((number, self.forge.pull_head_ref(PullNumber::new(number))?))
            })
            .collect();
        let mut wanted = vec![default.clone(), queue.clone(), record.clone()];
        wanted.extend(pulls.iter().map(|(_, reference)| reference.clone()));
        let mut fetched = shoal_git::fetch::references(self.checkout, self.remote, &wanted).await?;
        let refs = QueueRefs {
            default_head: (fetched.remove(&default))
                .with_context(|| format!("the remote has no branch {}", self.default_branch))?,
            queue_branch: fetched.remove(&queue),
            record: fetched.remove(&record),
        };
        let heads = (pulls.into_iter())
            .filter_map(|(number, reference)| Some((number, fetched.remove(&reference)?)))
            .collect();
        Ok((refs, heads))
    }

    /// Fetches the heads of PRs that the first fetch did not, such as those
    /// only the record names, so that candidates can replay them.
    async fn fetch_heads(&self, pulls: &BTreeMap<u64, Current>) -> Result<()> {
        let mut missing = Vec::new();
        for (number, pull) in pulls {
            let Some(head) = &pull.head_sha else { continue };
            if shoal_git::has_commit(self.checkout, head.as_str()).await? {
                continue;
            }
            missing.extend(self.forge.pull_head_ref(PullNumber::new(*number)));
        }
        if !missing.is_empty() {
            shoal_git::fetch::references(self.checkout, self.remote, &missing).await?;
        }
        Ok(())
    }

    /// A record that does not read is no record: the decision then replaces
    /// or deletes the batch, and the pushes still expect its commit.
    async fn stored_record(&self, record: &CommitId) -> Option<StoredRecord> {
        let read = shoal_git::batch_record::read(self.checkout, record)
            .await
            .ok()?;
        StoredRecord::parse(read.tip, &read.message).ok()
    }

    async fn read_pull(&self, number: u64) -> Result<Current> {
        let pull = self.forge.read(self.account, ItemKind::Pr, number).await;
        pull.with_context(|| format!("read {}", PullNumber::new(number).selector()))
    }

    /// `None` for a PR the forge names no head or base of.
    async fn queue_pr(&self, pull: &Current, queued: Option<&QueuedPr>) -> Result<Option<QueuePr>> {
        let (Some(head), Some(summary)) = (&pull.head_sha, &pull.item.pr) else {
            return Ok(None);
        };
        let number = pull.item.number;
        let label = match queued {
            Some(queued) => Some(QueueLabel {
                added_at: queued.added_at,
                head: (self.forge)
                    .labelled_head(self.account, PullNumber::new(number), self.label, head)
                    .await?,
            }),
            None => finished_label(pull.item.state, &pull.item.labels, self.label),
        };
        let checks = self.forge.commit_checks(self.account, head).await?;
        Ok(Some(QueuePr {
            number,
            state: pr_state(pull.item.state),
            head: head.clone(),
            base: summary.base.clone(),
            draft: summary.draft,
            gates_hold: self.gates_hold(pull, head),
            label,
            checks: own_checks(&checks),
            message: squash_message(number, &pull.item.title, &pull.body),
        }))
    }
}

impl Round<'_> {
    /// The merged or closed PRs that carry the label, which the read of
    /// queued PRs leaves out.
    async fn finished_labelled(&self) -> Result<Vec<u64>> {
        let search = Search {
            state: StateFilter::Closed,
            ..Search::labelled(self.label)
        };
        let finished = self.forge.list(self.account, ItemKind::Pr, &search).await?;
        Ok(finished.into_iter().map(|item| item.number).collect())
    }
}

/// The label on a merged or closed PR, which the read of queued PRs leaves
/// out, so that the queue removes it whoever added it.
fn finished_label(state: ItemState, labels: &[String], label: &str) -> Option<QueueLabel> {
    let finished = state != ItemState::Open;
    (finished && labels.iter().any(|carried| carried == label)).then_some(QueueLabel {
        added_at: UnixTime::EPOCH,
        head: None,
    })
}

fn pr_state(state: ItemState) -> PrState {
    match state {
        ItemState::Open => PrState::Open,
        ItemState::Merged => PrState::Merged,
        ItemState::Closed => PrState::Closed,
    }
}

/// The PR's title with its number, then its description, as a squash merge
/// on the forge writes it.
fn squash_message(number: u64, title: &str, body: &str) -> String {
    let title = format!("{title} (#{number})");
    match body.trim() {
        "" => title,
        body => format!("{title}\n\n{body}"),
    }
}

/// No check on the head counts as passed: nothing is pending or failed. A
/// cancelled check has judged nothing, as when the forge gave up on a job no
/// runner took, so it counts as pending until someone reruns it.
fn own_checks(checks: &[CommitCheck]) -> OwnChecks {
    let pending = |state: JobState| state.unfinished() || state == JobState::Cancelled;
    if checks.iter().any(|check| check.state == JobState::Failed) {
        OwnChecks::Failed
    } else if checks.iter().any(|check| pending(check.state)) {
        OwnChecks::Pending
    } else {
        OwnChecks::Passed
    }
}

#[cfg(test)]
mod tests;
