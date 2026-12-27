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
    driver::{Round, runs::QueueRuns},
    queued::{Labelled, QueuedPr},
    record::{StoredRecord, record_ref},
    snapshot::{OwnChecks, PrState, QueueLabel, QueuePr, RecordedPr, Snapshot, UnreadPr},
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
    pub failed_reads: Vec<FailedRead>,
    pub runs: QueueRuns,
}

/// What a round read of the PRs it looked up.
#[derive(Default)]
struct Reads {
    prs: Vec<QueuePr>,
    pulls: BTreeMap<u64, Current>,
    unread: Vec<UnreadPr>,
    failed: Vec<FailedRead>,
}

impl Reads {
    /// The head of each PR the snapshot holds, and the recorded head of
    /// each PR of `recorded` that did not read, which a landed record's
    /// replay needs.
    fn heads<'a>(
        &'a self,
        recorded: &'a [RecordedPr],
    ) -> impl Iterator<Item = (u64, &'a CommitId)> {
        let read = (self.prs.iter()).map(|pr| (pr.number, &pr.head));
        let unread = (recorded.iter())
            .filter(|pr| self.unread.iter().any(|unread| unread.number == pr.number))
            .map(|pr| (pr.number, &pr.head));
        read.chain(unread)
    }

    /// `queued` says whether PR `number` may be queued.
    fn fail(&mut self, number: u64, queued: bool, error: &anyhow::Error) {
        self.unread.push(UnreadPr { number, queued });
        let error = format!("{error:#}");
        self.failed.push(FailedRead {
            number,
            error,
            landing: None,
        });
    }

    /// Gives each failed read of a PR that the landed `recorded` replays
    /// the landing it holds up, kept in `record`.
    fn landed(&mut self, recorded: &[RecordedPr], record: &str) {
        let open: Vec<u64> = (recorded.iter())
            .filter(|recorded| {
                (self.prs.iter()).any(|pr| {
                    pr.number == recorded.number && pr.state == PrState::Open && pr.label.is_some()
                })
            })
            .map(|recorded| recorded.number)
            .collect();
        for read in &mut self.failed {
            if recorded.iter().any(|pr| pr.number == read.number) {
                read.landing = Some(Landing {
                    record: record.to_owned(),
                    open: open.clone(),
                });
            }
        }
    }
}

/// A PR the round could not read, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FailedRead {
    pub number: u64,
    pub error: String,
    pub landing: Option<Landing>,
}

/// A landed batch that keeps its record, merging nothing, until a PR it
/// replays reads: the record alone names the PR to mark merged.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Landing {
    pub record: String,
    /// The batch's PRs that read as still open and labelled, whose
    /// changes landed. A landing marks or unlabels them before it waits,
    /// unless its record does not verify.
    pub open: Vec<u64>,
}

impl Round<'_> {
    /// Reads the queue's refs, every queued PR, every PR the record names
    /// and every finished PR that still carries the label. A PR that does not
    /// read, or whose label history did not, fails only its own read: one of
    /// the label's PRs might be queued. The snapshot holds no candidates yet.
    ///
    /// The runs come before the refs: a run listed on a commit that the queue
    /// branch then lacks belongs to a batch that is gone, never to one pushed
    /// in between.
    pub(crate) async fn observe(&self, labelled: Labelled) -> Result<Observed> {
        let numbers: Vec<u64> = labelled.queued.iter().map(|pr| pr.number).collect();
        let runs = self.queue_runs().await?;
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
        let mut reads = self.read_prs(numbers, labelled, &runs).await;
        let recorded = stored.as_ref().map_or(&[][..], |stored| &stored.record.prs);
        self.fetch_heads(reads.heads(recorded)).await?;
        let record_landed = match &stored {
            Some(stored) => {
                let (tip, head) = (&stored.record.tip, &refs.default_head);
                shoal_git::contains(self.checkout, head, tip).await?
            }
            None => false,
        };
        if record_landed {
            reads.landed(recorded, &record_ref(self.default_branch));
        }
        let unfinished_runs = self.unfinished_runs(&runs, &refs.default_head).await?;
        let snapshot = Snapshot {
            default_branch: self.default_branch.clone(),
            default_head: refs.default_head.clone(),
            prs: reads.prs,
            unread: reads.unread,
            queue_branch: refs.queue_branch.clone(),
            record: stored.map(|stored| stored.record),
            record_landed,
            unfinished_runs,
            newest_run: runs.newest(),
            candidates: Vec::new(),
        };
        Ok(Observed {
            snapshot,
            refs,
            pulls: reads.pulls,
            failed_reads: reads.failed,
            runs,
        })
    }

    /// Reads the PRs `numbers` name, except those whose label history did
    /// not read, which stay unread with the rest that fail.
    async fn read_prs(&self, mut numbers: Vec<u64>, labelled: Labelled, runs: &QueueRuns) -> Reads {
        let mut reads = Reads::default();
        for label in labelled.unread {
            reads.fail(label.number, true, &label.error);
        }
        numbers.retain(|number| !reads.unread.iter().any(|pr| pr.number == *number));
        for number in numbers {
            let label = labelled.queued.iter().find(|pr| pr.number == number);
            match self.read_pr(number, label, runs).await {
                Ok((pull, pr)) => {
                    reads.prs.extend(pr);
                    reads.pulls.insert(number, pull);
                }
                Err(error) => reads.fail(number, label.is_some(), &error),
            }
        }
        reads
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

    /// Fetches each of `heads` that the first fetch did not, such as those
    /// only the record names, so that candidates can replay them.
    async fn fetch_heads(&self, heads: impl Iterator<Item = (u64, &CommitId)>) -> Result<()> {
        let mut missing = Vec::new();
        for (number, head) in heads {
            if shoal_git::has_commit(self.checkout, head.as_str()).await? {
                continue;
            }
            missing.extend(self.forge.pull_head_ref(PullNumber::new(number)));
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

    /// The PR `number` as the forge serves it, and as the snapshot holds it.
    async fn read_pr(
        &self,
        number: u64,
        queued: Option<&QueuedPr>,
        runs: &QueueRuns,
    ) -> Result<(Current, Option<QueuePr>)> {
        let pull = self.forge.read(self.account, ItemKind::Pr, number).await?;
        let pr = self.queue_pr(&pull, queued, runs).await?;
        Ok((pull, pr))
    }

    /// `None` for a PR the forge names no head or base of.
    async fn queue_pr(
        &self,
        pull: &Current,
        queued: Option<&QueuedPr>,
        runs: &QueueRuns,
    ) -> Result<Option<QueuePr>> {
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
        let checks = runs.without_queue_checks(self.forge, checks);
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
        (self.forge)
            .list_numbers(self.account, ItemKind::Pr, &search)
            .await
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
