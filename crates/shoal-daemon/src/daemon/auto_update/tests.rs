use super::*;
use crate::protocol::WorkPlace;
use crate::state::WorkspaceState;

#[test]
fn a_held_back_restart_is_reported_once_after_its_patience() {
    let found = Instant::now();
    assert!(!report_due(
        found,
        false,
        found + PATIENCE - Duration::from_secs(1)
    ));
    assert!(report_due(found, false, found + PATIENCE));
    assert!(!report_due(found, true, found + 2 * PATIENCE));
}

#[test]
fn a_held_back_restart_names_the_work_it_waits_for() {
    let workspace = WorkPlace {
        id: "ws-1".into(),
        number: 3.into(),
        name: "api".parse().unwrap(),
    };
    let work = [Work::Workspace {
        workspace,
        state: WorkspaceState::Preparing,
    }];
    let message = held_back(&work);
    assert!(
        message.contains("once 3 api (preparing) no longer runs"),
        "{message}"
    );
}
