use super::*;

fn id(name: &str) -> SpaceId {
    SpaceId::from(name)
}

fn moved(names: &[&str]) -> HashSet<SpaceId> {
    names.iter().map(|name| id(name)).collect()
}

fn on_space(waiting: Option<&str>, on: &str) -> SpaceWait {
    SpaceWait {
        waiting: waiting.map(id),
        on: WaitedFor::Space(id(on)),
    }
}

fn on_queued_agent(waiting: &str, on: Option<&str>) -> SpaceWait {
    SpaceWait {
        waiting: Some(id(waiting)),
        on: WaitedFor::QueuedAgent(on.map(id)),
    }
}

/// A wait between spaces that both stay is the move's no concern.
#[test]
fn a_wait_outside_the_move_stays() {
    let waits = vec![
        on_space(Some("x"), "y"),
        on_queued_agent("x", None),
        on_queued_agent("x", Some("y")),
    ];
    assert_eq!(parted(&moved(&["a"]), waits), []);
}

/// A moved space's agent that waits for a space or an agent, whether it
/// stays or moves too, and an agent that stays and waits for a moved space
/// or its queued agent, are parted.
#[test]
fn a_wait_with_a_moved_side_is_parted() {
    let leaving = on_space(Some("a"), "stays");
    let together = on_space(Some("a"), "b");
    let staying = on_space(Some("stays"), "a");
    let unopened = on_space(None, "b");
    let on_agent = on_queued_agent("a", None);
    let on_moved_agent = on_queued_agent("stays", Some("b"));
    let waits = vec![
        leaving.clone(),
        together.clone(),
        staying.clone(),
        unopened.clone(),
        on_agent.clone(),
        on_moved_agent.clone(),
    ];
    let parted = parted(&moved(&["a", "b"]), waits);
    let expected = [
        leaving,
        together,
        staying,
        unopened,
        on_agent,
        on_moved_agent,
    ];
    assert_eq!(parted, expected);
}

#[test]
fn the_refusal_names_each_parted_wait() {
    let parted = [
        on_space(Some("a"), "b"),
        on_space(None, "a"),
        on_queued_agent("c", Some("a")),
    ];
    let error = ensure_none_parted(&parted, |space| format!("space {space}")).unwrap_err();
    let error = format!("{error:#}");
    for expected in [
        "the agent queued in space a waits for space b",
        "an agent queued to open a new space waits for space a",
        "the agent queued in space c waits for the agent queued in space a",
    ] {
        assert!(error.contains(expected), "{error}");
    }
    assert!(ensure_none_parted(&[], |space| space.to_string()).is_ok());
}
