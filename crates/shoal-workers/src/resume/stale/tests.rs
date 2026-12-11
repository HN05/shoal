use shoal_protocol::recovery::ExecutionReport;

use super::resolved;
use crate::state::ExecutionState;

fn report(id: &str, cleared: bool) -> ExecutionReport {
    ExecutionReport {
        id: id.into(),
        state: ExecutionState::Unknown,
        connected: false,
        wrapper_alive: false,
        processes: Vec::new(),
        unverified_processes: Vec::new(),
        unreadable_processes: Vec::new(),
        cleared,
        notes: Vec::new(),
    }
}

#[test]
fn a_selected_execution_is_resolved_once_cleared_or_gone() {
    let selected = "run".into();
    assert!(resolved(&[report("run", true)], &selected));
    assert!(!resolved(&[report("run", false)], &selected));
    // The daemon's own reconciliation forgot it between the inspection and
    // this repair.
    assert!(resolved(&[report("other", false)], &selected));
}
