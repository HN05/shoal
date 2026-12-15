use anyhow::anyhow;
use shoal_protocol::space_state::SpaceState;
use shoal_protocol::test_support::states;

use super::*;

/// The space `name` as the hub's directory lists it on another machine, or
/// in its pool where `pooled`, done where `done`.
pub(crate) fn listed(name: &str, pooled: bool, done: bool) -> Listed {
    let mut listed: Listed = serde_json::from_value(serde_json::json!({
        "machine": "desk", "id": SpaceId::generate(), "number": 7, "name": name,
        "status": "queued", "pooled": pooled, "parent": SpaceId::ROOT, "reported_at": 0,
    }))
    .unwrap();
    let snapshot = states::running(None);
    let snapshot = if done {
        states::done(snapshot)
    } else {
        snapshot
    };
    listed.space.space_state = Some(SpaceState::of(&snapshot));
    listed
}

fn name(progress: &Progress) -> Option<&str> {
    match progress {
        Progress::Complete => None,
        Progress::Removed(name) | Progress::Done(name) | Progress::Waiting(name) => Some(name),
    }
}

#[test]
fn a_space_elsewhere_clears_once_its_machine_records_it_done() {
    let id = SpaceId::generate();
    let working = listed("working", false, false);
    let done = listed("done", false, true);
    assert!(matches!(
        progress(&id, Ok(Found::Listed(&working))),
        Progress::Waiting(_)
    ));
    let cleared = progress(&id, Ok(Found::Listed(&done)));
    assert!(matches!(cleared, Progress::Done(_)));
    assert_eq!(name(&cleared), Some("done"));
}

#[test]
fn a_pooled_space_is_not_done() {
    let pooled = listed("pooled", true, true);
    let id = SpaceId::generate();
    assert!(matches!(
        progress(&id, Ok(Found::Listed(&pooled))),
        Progress::Waiting(_)
    ));
}

#[test]
fn a_missing_space_needs_completion_evidence() {
    let id = SpaceId::generate();
    assert!(matches!(
        progress(&id, Ok(Found::Nowhere)),
        Progress::Removed(_)
    ));
    assert!(matches!(
        progress(&id, Ok(Found::CompletedRemoval)),
        Progress::Complete
    ));
}

#[test]
fn a_space_another_machine_claimed_before_its_first_report_waits_under_its_id() {
    let id = SpaceId::generate();
    let claimed = Claimed {
        machine: "desk".to_owned().into(),
        space: id.clone(),
        number: None,
    };
    let waiting = progress(&id, Ok(Found::Claimed(&claimed)));
    assert!(matches!(waiting, Progress::Waiting(_)));
    assert_eq!(name(&waiting), Some(id.as_str()));
}

#[test]
fn a_space_the_hub_cannot_be_asked_about_waits_under_its_id() {
    let id = SpaceId::generate();
    let unread = progress(&id, Err(anyhow!("the hub cannot be reached")));
    assert_eq!(name(&unread), Some(id.as_str()));
}

pub(crate) fn admission(present: bool, completed: bool, transferring: bool) -> bool {
    let space = listed("api", false, completed);
    let claim = Claimed {
        machine: space.machine.clone(),
        space: space.space.id.clone(),
        number: None,
    };
    let found = match (present, completed) {
        _ if transferring => Found::Claimed(&claim),
        (true, _) => Found::Listed(&space),
        (false, true) => Found::CompletedRemoval,
        (false, false) => Found::Nowhere,
    };
    let checked = progress(&space.space.id, Ok(found));
    super::super::readiness_of(vec![checked]) == super::super::Readiness::Ready
}
