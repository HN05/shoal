use std::collections::BTreeMap;
use std::ops::ControlFlow;

use shoal_refs::CommitId;

use crate::merge_queue::snapshot::{CandidateCheck, Replay, Snapshot, TipRecord};
use crate::merge_queue::step::Step;

/// A record that a rebuilt candidate confirmed. Only [`verify`] makes one, so
/// no decision lands a commit or marks a PR merged on the record's word alone.
pub(super) struct VerifiedTip<'a> {
    record: &'a TipRecord,
    checks: &'a BTreeMap<String, CandidateCheck>,
}

impl<'a> VerifiedTip<'a> {
    pub(super) fn commit(&self) -> &'a CommitId {
        &self.record.tip
    }

    pub(super) fn record(&self) -> &'a TipRecord {
        self.record
    }

    pub(super) fn checks(&self) -> &'a BTreeMap<String, CandidateCheck> {
        self.checks
    }
}

/// `None` when the queue has no record, the record replays no PR, or the
/// candidate of the record's inputs differs from what the record claims.
pub(super) fn verify(snapshot: &Snapshot) -> ControlFlow<Step, Option<VerifiedTip<'_>>> {
    let Some(record) = snapshot
        .record
        .as_ref()
        .filter(|record| !record.prs.is_empty())
    else {
        return ControlFlow::Continue(None);
    };
    let inputs = record.inputs();
    let Some(replay) = snapshot.replay(&inputs) else {
        return ControlFlow::Break(Step::Build(inputs));
    };
    let Replay::Built { tip, lasts, checks } = replay else {
        return ControlFlow::Continue(None);
    };
    let claimed = record.prs.iter().map(|pr| &pr.last);
    let matches = *tip == record.tip && lasts.iter().eq(claimed);
    ControlFlow::Continue(matches.then_some(VerifiedTip { record, checks }))
}
