use shoal_ids::space_ids::{SpaceId, SpaceNumber};
use shoal_refs::CommitId;

use super::*;
use crate::revert::tests::{forge_revert, git_revert, opened};
use RevertState::{Asking, Creating, Finishing, Opening, Preparing, Removing, Reverting};

fn workspace() -> SpaceId {
    SpaceId::from("revert-4")
}

fn start() -> CommitId {
    "0123456789abcdef0123456789abcdef01234567".into()
}

/// The Git revert as it stands once each step before `state` did its
/// part.
fn at(state: RevertState) -> RevertRecord {
    let created = !matches!(state, Asking | Creating);
    let prepared = created && state != Preparing;
    RevertRecord {
        workspace: created.then(workspace),
        start: prepared.then(start),
        ..git_revert()
    }
}

fn reported(state: RevertState, record: &RevertRecord, event: RevertEvent) -> Decision {
    decide(state, record, &Event::Worker(&event)).unwrap()
}

fn failing(state: RevertState, step: RevertStep) -> Decision {
    let failed = RevertEvent::Failed {
        step,
        message: "it broke".to_owned(),
    };
    reported(state, &at(state), failed)
}

fn moved(decision: &Decision) -> Option<RevertState> {
    match decision.next {
        Next::Move(state) => Some(state),
        _ => None,
    }
}

#[test]
fn a_revert_begins_with_the_forge_where_it_reverts_and_else_with_git() {
    assert_eq!(first(&forge_revert()), Asking);
    assert_eq!(first(&git_revert()), Creating);
}

#[test]
fn each_step_of_a_git_revert_moves_it_on_and_records_what_it_made() {
    let created = reported(
        Creating,
        &at(Creating),
        RevertEvent::Created {
            workspace: workspace(),
        },
    );
    assert_eq!(moved(&created), Some(Preparing));
    assert_eq!(created.record.unwrap().workspace, Some(workspace()));
    let prepared = reported(
        Preparing,
        &at(Preparing),
        RevertEvent::Prepared { start: start() },
    );
    assert_eq!(moved(&prepared), Some(Reverting));
    assert_eq!(prepared.record.unwrap().start, Some(start()));
    let reverted = reported(Reverting, &at(Reverting), RevertEvent::Reverted);
    assert_eq!(moved(&reverted), Some(Opening));
    let opening = reported(
        Opening,
        &at(Opening),
        RevertEvent::Opened { outcome: opened() },
    );
    assert_eq!(moved(&opening), Some(Finishing));
    let line = opening.record.unwrap().opened;
    assert_eq!(
        line.as_deref(),
        Some("https://forge.example/team/repo/pulls/9")
    );
    let finished = reported(Finishing, &at(Finishing), RevertEvent::Finished);
    assert_eq!(finished.next, Next::End(Ending::Opened { warning: None }));
}

#[test]
fn the_forges_revert_ends_with_its_answer() {
    let opened = reported(
        Asking,
        &forge_revert(),
        RevertEvent::Opened { outcome: opened() },
    );
    assert_eq!(opened.next, Next::End(Ending::Opened { warning: None }));
    let failed = failing(Asking, RevertStep::Ask);
    assert_eq!(
        failed.next,
        Next::End(Ending::Failed {
            message: "it broke".to_owned()
        })
    );
}

#[test]
fn a_failure_before_the_revert_commit_removes_the_workspace() {
    for (state, step) in [
        (Creating, RevertStep::Create),
        (Preparing, RevertStep::Prepare),
        (Reverting, RevertStep::Revert),
    ] {
        let failed = failing(state, step);
        assert_eq!(moved(&failed), Some(Removing), "{state}");
        let record = failed.record.unwrap();
        assert_eq!(record.failure.as_deref(), Some("it broke"));
        let removed = reported(Removing, &record, RevertEvent::Removed);
        assert_eq!(
            removed.next,
            Next::End(Ending::Failed {
                message: "it broke".to_owned()
            })
        );
    }
}

#[test]
fn a_failure_after_the_revert_commit_keeps_the_workspace() {
    let unopened = failing(Opening, RevertStep::Open);
    assert_eq!(
        unopened.next,
        Next::End(Ending::Unopened {
            message: "it broke".to_owned()
        })
    );
    let unfinished = failing(Finishing, RevertStep::Finish);
    let Next::End(Ending::Opened {
        warning: Some(warning),
    }) = unfinished.next
    else {
        panic!("{:?}", unfinished.next);
    };
    assert!(warning.contains("it broke"), "{warning}");
}

#[test]
fn a_failed_removal_ends_the_revert_with_both_failures() {
    let record = RevertRecord {
        failure: Some("setup failed".to_owned()),
        ..at(Removing)
    };
    let failed = RevertEvent::Failed {
        step: RevertStep::Remove,
        message: "busy".to_owned(),
    };
    let Next::End(Ending::Failed { message }) = reported(Removing, &record, failed).next else {
        panic!("a failed removal ends the revert");
    };
    assert!(
        message.contains("setup failed") && message.contains("busy"),
        "{message}"
    );
}

#[test]
fn a_cancel_before_the_pr_opens_undoes_the_revert() {
    for state in [Preparing, Reverting] {
        let cancelled = decide(state, &at(state), &Event::Cancel).unwrap();
        assert_eq!(moved(&cancelled), Some(Removing), "{state}");
        assert!(cancelled.interrupt, "{state}");
        let record = cancelled.record.unwrap();
        let removed = reported(Removing, &record, RevertEvent::Removed);
        assert_eq!(removed.next, Next::End(Ending::Cancelled), "{state}");
    }
}

#[test]
fn a_cancel_while_the_workspace_is_created_removes_it_once_it_exists() {
    let cancelled = decide(Creating, &at(Creating), &Event::Cancel).unwrap();
    assert_eq!(cancelled.next, Next::Stay);
    assert!(cancelled.interrupt);
    let record = cancelled.record.unwrap();
    let created = RevertEvent::Created {
        workspace: workspace(),
    };
    assert_eq!(moved(&reported(Creating, &record, created)), Some(Removing));
    let failed = RevertEvent::Failed {
        step: RevertStep::Create,
        message: "interrupted".to_owned(),
    };
    let failed = reported(Creating, &record, failed);
    assert_eq!(moved(&failed), Some(Removing));
    let record = failed.record.unwrap();
    assert_eq!(record.workspace, Some(workspace()));
    let removed = reported(Removing, &record, RevertEvent::Removed);
    assert_eq!(removed.next, Next::End(Ending::Cancelled));
}

#[test]
fn a_cancel_once_the_pr_opens_lets_the_revert_finish() {
    for state in [Asking, Opening, Finishing, Removing] {
        let record = match state {
            Asking => forge_revert(),
            state => at(state),
        };
        let cancelled = decide(state, &record, &Event::Cancel).unwrap();
        assert_eq!(cancelled, Decision::stay(), "{state}");
    }
}

#[test]
fn a_step_a_cancel_overtook_changes_nothing_but_an_unexpected_one_is_refused() {
    let stale = reported(Removing, &at(Removing), RevertEvent::Reverted);
    assert_eq!(stale, Decision::stay());
    let early = RevertEvent::Opened { outcome: opened() };
    assert!(decide(Reverting, &at(Reverting), &Event::Worker(&early)).is_err());
    let begun = reported(Reverting, &at(Reverting), RevertEvent::Begun);
    assert_eq!(begun, Decision::stay());
}

#[test]
fn a_restart_resumes_every_step_but_the_forges() {
    for state in [Creating, Preparing, Reverting, Opening, Finishing, Removing] {
        let record = RevertRecord {
            worker: Some("worker-1".to_owned()),
            ..at(state)
        };
        let restarted = decide(state, &record, &Event::Restarted { created: None }).unwrap();
        assert_eq!(restarted.next, Next::Stay, "{state}");
        let record = restarted.record.unwrap();
        assert!(record.resumed && record.worker.is_none(), "{state}");
    }
    let asking = decide(Asking, &forge_revert(), &Event::Restarted { created: None }).unwrap();
    let Next::End(Ending::Failed { message }) = asking.next else {
        panic!("a restart while the forge reverts ends the revert");
    };
    assert!(message.contains("Check the forge"), "{message}");
    assert!(asking.record.is_some_and(|record| record.resumed));
}

#[test]
fn a_restart_while_the_workspace_is_created_takes_the_workspace_on_its_branch() {
    let created = workspace();
    let restarted = Event::Restarted {
        created: Some(&created),
    };
    let adopted = decide(Creating, &at(Creating), &restarted).unwrap();
    assert_eq!(moved(&adopted), Some(Preparing));
    let record = adopted.record.unwrap();
    assert_eq!(record.workspace, Some(workspace()));
    assert!(record.resumed);
    let cancelled = RevertRecord {
        cancelled: true,
        ..at(Creating)
    };
    assert_eq!(
        moved(&decide(Creating, &cancelled, &restarted).unwrap()),
        Some(Removing)
    );
}

#[test]
fn each_state_names_the_step_its_worker_takes() {
    let repository = RepositoryId::from("repo");
    let action = |state, record: &RevertRecord| action(state, record, &repository).unwrap();
    assert!(
        matches!(action(Asking, &forge_revert()), RevertAction::Ask { space, .. } if space == "work")
    );
    let RevertAction::Create {
        parent, name, base, ..
    } = action(Creating, &at(Creating))
    else {
        panic!("a revert creates its workspace first");
    };
    assert_eq!(
        (parent, name, base),
        (SpaceId::from("work"), "revert-4".to_owned(), "main".into())
    );
    assert!(matches!(
        action(Preparing, &at(Preparing)),
        RevertAction::Prepare { .. }
    ));
    let RevertAction::Revert { start: from, .. } = action(Reverting, &at(Reverting)) else {
        panic!("a prepared workspace reverts");
    };
    assert_eq!(from, start());
    assert!(matches!(
        action(Opening, &at(Opening)),
        RevertAction::Open { .. }
    ));
    assert!(matches!(
        action(Finishing, &at(Finishing)),
        RevertAction::Finish { .. }
    ));
    assert!(matches!(
        action(Removing, &at(Removing)),
        RevertAction::Remove { .. }
    ));
    assert!(super::action(Reverting, &at(Preparing), &repository).is_err());
}

#[test]
fn a_pr_that_failed_to_open_names_the_workspace_that_keeps_the_commit() {
    let number = Some(Selector::from(SpaceNumber::from(12)));
    let unopened = Ending::Unopened {
        message: "push failed".to_owned(),
    };
    let RevertEnd::Failed { message } = end(unopened, number) else {
        panic!("a PR that failed to open fails the revert");
    };
    assert!(
        message.contains("shoal pr open --workspace s12"),
        "{message}"
    );
}

#[test]
fn loss_keeps_the_attempt_until_reassignment_and_only_a_restart_requests_an_alert() {
    for resumed in [false, true] {
        let record = RevertRecord {
            resumed,
            worker: Some("revert/1".into()),
            ..at(Opening)
        };
        let outcome = opened();
        let lost = Event::Lost {
            created: None,
            opened: Some(&outcome),
        };
        let recovered = decide(Opening, &record, &lost).unwrap();
        assert_eq!(
            recovered,
            reported(
                Opening,
                &record,
                RevertEvent::Opened {
                    outcome: outcome.clone()
                }
            )
        );
        let finishing = recovered.record.unwrap();
        assert_eq!(finishing.worker, record.worker);
        assert_eq!(finishing.resumed, resumed);
        assert_eq!(
            decide(Finishing, &finishing, &lost).unwrap().next,
            Next::Stay
        );
    }
}

#[test]
fn creation_refuses_a_workspace_other_than_the_reserved_one() {
    let created = RevertEvent::Created {
        workspace: "other".into(),
    };
    let error = decide(Creating, &at(Creating), &Event::Worker(&created)).unwrap_err();
    assert!(error.to_string().contains("reserve"), "{error}");
}
