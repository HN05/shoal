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

/// A launch that stays here and waits for a moved space or the agent
/// queued there is parted, whether it has opened its space or not.
#[test]
fn a_staying_wait_on_a_moved_space_is_parted() {
    let staying = on_space(Some("stays"), "a");
    let unopened = on_space(None, "b");
    let on_moved_agent = on_queued_agent("stays", Some("b"));
    let waits = vec![staying.clone(), unopened.clone(), on_moved_agent.clone()];
    let parted = parted(&moved(&["a", "b"]), waits);
    assert_eq!(parted, [staying, unopened, on_moved_agent]);
}

/// A moved launch's own wait goes with it, whatever it waits for, since
/// the destination keeps it failed for `shoal resume`.
#[test]
fn a_moved_launch_s_own_wait_is_not_parted() {
    let waits = vec![
        on_space(Some("a"), "stays"),
        on_space(Some("a"), "b"),
        on_queued_agent("a", None),
        on_queued_agent("a", Some("b")),
    ];
    assert_eq!(parted(&moved(&["a", "b"]), waits), []);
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
