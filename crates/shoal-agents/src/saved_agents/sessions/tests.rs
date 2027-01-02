use anyhow::Result;
use shoal_store::test_support::{migrated_with, seeds, write};

use super::*;

pub(super) fn samples() -> Vec<SessionDetails> {
    let samples = serde_json::json!([
        {"reported": "s1"},
        {"carried": {"session": "s0", "moved": true, "converted": true}},
        {"carried": {
            "copied": {"earlier_files": true, "held_elsewhere": true},
            "handoff": {"told": "Carry on", "note": "note"}
        }},
        {"carried": {"copied": {}, "handoff": {"told": "Carry on"}}},
        {},
        {"carried": {"restart": {"fresh": true}}},
        {"carried": {"restart": {"prompt": "Check disk usage"}}}
    ]);
    serde_json::from_value(samples).unwrap()
}

#[test]
fn a_reported_session_replaces_the_one_carried_until_it_ends() -> Result<()> {
    let mut db = migrated_with(crate::migrations::TESTED)?;
    let tx = write(&mut db)?;
    let space = SpaceId::from("space");
    seeds::bare_space(&tx, &space)?;
    let execution = ExecutionId::from("restored");
    let key = (&space, &execution);
    let carried = Carried {
        session: Some("saved".into()),
        converted: true,
        ..Carried::default()
    };
    carry(&tx, key, carried.clone())?;
    assert_eq!(continued(&tx.state(), &execution), carried);

    assert!(report(&tx, key, &"reported".into())?);
    assert!(!report(&tx, key, &"reported".into())?);
    assert_eq!(
        continued(&tx.state(), &execution).session,
        Some("reported".into())
    );
    assert_eq!(
        of_space(&tx.state(), &space),
        [AgentSessionId::from("reported")]
    );

    forget(&tx, &execution);
    assert_eq!(continued(&tx.state(), &execution), Carried::default());
    Ok(())
}
