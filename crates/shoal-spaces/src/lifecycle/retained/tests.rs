use shoal_store::test_support::{lifecycles::put_workspace, migrated_with, seeds, write};

use super::*;
use crate::events::EventKind;
use crate::state::WorkspaceState::Ready;

#[test]
fn a_stopped_removal_retains_only_a_workspace_it_still_holds() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let tx = write(&mut db).unwrap();
    // A removal held `held` when the daemon stopped; `other` an operation
    // made ready again before the daemon retains it.
    for id in ["held", "other"] {
        seeds::ready_workspace(&tx, "r", id, id).unwrap();
        put_workspace(&tx, &id.into(), Removing).unwrap();
    }
    put_workspace(&tx, &"other".into(), Ready).unwrap();
    for id in ["held", "other"] {
        retain(&tx, &id.into(), EventCause::Manual, "the daemon stopped").unwrap();
    }
    let outcome = |id: &str| {
        let state: WorkspaceState = tx
            .query_row("SELECT state FROM workspaces WHERE id=?1", [id], |row| {
                row.get(0)
            })
            .unwrap();
        let retained = events::newest_of(&tx, &id.into(), &[EventKind::Retained]).unwrap();
        (state, retained.and_then(|event| event.error))
    };
    assert_eq!(
        [outcome("held"), outcome("other")],
        [(Failed, Some("the daemon stopped".into())), (Ready, None)]
    );
}
