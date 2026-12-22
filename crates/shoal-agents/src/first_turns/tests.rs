use super::*;

#[test]
fn an_unprompted_session_waits_at_its_empty_prompt_until_a_turn_starts() {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED).unwrap();
    let db = &shoal_store::test_support::write(&mut db).unwrap();
    let id = SpaceId::from("space");
    opened(db, &id, NewSession::Unprompted);
    assert!(at_empty_prompt(&db.state(), &id));
    // Its session start reports it idle, which starts no turn.
    follow_state(db, &id, AgentState::Idle);
    assert!(at_empty_prompt(&db.state(), &id));
    follow_state(db, &id, AgentState::Working);
    assert!(!at_empty_prompt(&db.state(), &id));
}

#[test]
fn a_prompted_session_replaces_one_that_waited_at_its_empty_prompt() {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED).unwrap();
    let db = &shoal_store::test_support::write(&mut db).unwrap();
    let id = SpaceId::from("space");
    opened(db, &id, NewSession::Unprompted);
    opened(db, &id, NewSession::Prompted);
    assert!(!at_empty_prompt(&db.state(), &id));
}
