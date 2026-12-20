use serde_json::json;
use shoal_ids::space_ids::SpaceId;
use shoal_refs::CommitId;

use super::record::{MergeRecord, PlannedMerge};
use crate::forge::items::action::MergeMethod;
use crate::model::{MergeOptions, MergePush, MergedBranch, PulledBranch};

pub(crate) fn workspace() -> SpaceId {
    SpaceId::from("work-1")
}

pub(crate) fn origin() -> MergePush {
    MergePush {
        remote: "origin".to_owned(),
        reference: "refs/heads/main".to_owned(),
    }
}

/// The plan of a merge of `feature` into `main`, which pushes to `push`.
pub(crate) fn planned(push: Option<MergePush>) -> PlannedMerge {
    PlannedMerge {
        branch: "feature".into(),
        source: CommitId::from("b".repeat(40)),
        method: MergeMethod::Merge,
        default_refresh: PulledBranch {
            branch: "main".into(),
            repository_id: "repo-1".into(),
            previous_commit: CommitId::from("a".repeat(40)),
            commit: CommitId::from("a".repeat(40)),
            updated: false,
            skipped: None,
        },
        push,
    }
}

/// The merge the default branch holds once `planned` merged.
pub(crate) fn landed(planned: &PlannedMerge) -> MergedBranch {
    planned.landed_at(&workspace(), CommitId::from("c".repeat(40)))
}

/// The record of a merge that the worker `worker-1` carries out as the
/// user, before its execution planned anything.
pub(crate) fn record() -> MergeRecord {
    MergeRecord {
        worker: Some("worker-1".to_owned()),
        ..MergeRecord::begun(MergeOptions::default(), crate::scope::Caller::root())
    }
}

/// A record for each step a merge stands at, the first a cancelled merge
/// an agent confirmed, then one for each shape of what another machine
/// vouched for the space that asked, then one that keeps nothing but its
/// options.
pub(crate) fn samples() -> Vec<MergeRecord> {
    let pushes = planned(Some(origin()));
    let local = PlannedMerge {
        default_refresh: PulledBranch {
            skipped: Some("main has no upstream; merging on its local state".to_owned()),
            ..pushes.default_refresh.clone()
        },
        ..planned(None)
    };
    let confirmed = json!({"head": "b".repeat(40), "method": "rebase",
        "message": "Add the feature", "default_commit": "a".repeat(40), "push": origin(),
        "changed_on_both_sides": ["migrations/7.sql"]});
    let options = json!({"push": true, "method": "squash", "message": "Add the feature",
        "confirmed": confirmed, "worker": "op-1/2"});
    let merging = json!({"merge": options, "scope_space_id": "work-1", "worker": "op-1/2",
        "planned": pushes, "cancelled": true});
    let pushed = MergedBranch {
        pushed_to: Some("origin".to_owned()),
        ..landed(&pushes)
    };
    let plain = json!({"head": "b".repeat(40), "method": "merge",
        "default_commit": "a".repeat(40)});
    let pushing = json!({"merge": {"confirmed": plain}, "worker": "op-2/1",
        "planned": pushes, "merged": pushed, "resumed": true});
    let landed_locally = json!({"merge": {}, "planned": local, "merged": landed(&local)});
    let elsewhere = crate::starts::waiting::records::tests::vouched()
        .map(|vouched| json!({"merge": {}, "scope_space_id": "hub-space", "vouched": vouched}));
    let begun = json!({"merge": {}});
    [merging, pushing, landed_locally]
        .into_iter()
        .chain(elsewhere)
        .chain([begun])
        .map(|record| serde_json::from_value(record).unwrap())
        .collect()
}

/// Record a merge of `workspace` into the default branch of `repository`
/// that planned a push and stands at `state`, carried out under a claim of
/// this run.
pub(crate) fn record_merge_that_pushes(
    tx: &shoal_store::Write<'_>,
    workspace: &SpaceId,
    repository: &shoal_ids::repository_ids::RepositoryId,
    state: super::record::MergeState,
) {
    use shoal_daemon_base::claims::ClaimId;
    use shoal_protocol::protocol::operations::merge::MergeEvent;
    use shoal_store::claims::{ClaimKind, ClaimMode, StoredClaim};

    use super::{decide::Facts, operation};

    let claim = ClaimId::new(41);
    shoal_store::test_support::seeds::claim(
        tx,
        StoredClaim {
            id: claim,
            kind: ClaimKind::OperationStep,
            mode: ClaimMode::Exclusive,
            subjects: vec!["merge:pushing".to_owned()],
            daemon_run: "run".to_owned(),
        },
    );
    let mut plan = planned(Some(origin()));
    plan.default_refresh.repository_id = repository.clone();
    let unassigned = MergeRecord {
        worker: None,
        ..record()
    };
    let begun = operation::begin(tx, workspace, unassigned, claim).unwrap();
    operation::assign(tx, begun.id, claim, "pushing/1").unwrap();
    operation::plan(tx, "pushing/1", workspace, &plan).unwrap();
    if state == super::record::MergeState::Pushing {
        let merged = Box::new(landed(&plan));
        let event = MergeEvent::Merged { merged };
        operation::report(tx, "pushing/1", &event, &Facts::default()).unwrap();
    }
}
