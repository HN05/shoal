use super::*;
use crate::model::Completion;
use crate::state::WorkspaceState;

#[test]
fn open_work_records_its_blockers() {
    let snapshot = SpaceSnapshot {
        blocked: true,
        ..SpaceSnapshot::workspace(WorkspaceState::Ready)
    };
    let work = Work::of(&snapshot);
    assert_eq!(work.done, None);
    assert!(work.blocked);
}

#[test]
fn done_work_carries_its_head_and_cleanup() {
    let head: CommitId = "0123456789abcdef0123456789abcdef01234567".parse().unwrap();
    let snapshot = SpaceSnapshot {
        completion: Some(Completion {
            head: head.clone(),
            cleanup: false,
            integrated: true,
            results: Vec::new(),
            summary: Some("found it".to_owned()),
            error: None,
        }),
        ..SpaceSnapshot::chat()
    };
    let done = Done {
        head,
        cleanup: false,
        integrated: true,
    };
    assert_eq!(Work::of(&snapshot).done, Some(done));
}
