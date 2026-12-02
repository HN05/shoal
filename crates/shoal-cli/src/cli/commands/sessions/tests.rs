use std::path::Path;

use shoal_protocol::space_state::SpaceState;
use shoal_protocol::test_support::{self, states};

use super::*;

/// The chat `id` whose state `snapshot` records.
fn chat(id: &str, snapshot: &shoal_protocol::space_state::SpaceSnapshot) -> Space {
    let mut chat = test_support::chat(id, Some("repo"), "chat", Path::new("/repo"));
    chat.space_state = SpaceState::of(snapshot);
    chat
}

#[test]
fn attaching_reaches_a_running_or_asleep_chat_and_every_workspace() {
    let mut asleep = states::chat(false);
    asleep.agent.asleep = Some(shoal_protocol::model::Asleep {
        reason: "idle".into(),
        wakes_when: "a message arrives".into(),
        keeps: Vec::new(),
        held_by: None,
    });
    let mut stopped = states::chat(false);
    stopped.agent.last_session = true;
    let workspace = test_support::workspace("w", "repo", "w", Path::new("/w"));
    let spaces = Spaces(vec![
        chat("running", &states::chat(true)),
        chat("asleep", &asleep),
        chat("stopped", &stopped),
        workspace.into(),
    ]);
    let reached: Vec<String> = (attachable(spaces).0.iter())
        .map(|space| space.id.to_string())
        .collect();
    assert_eq!(reached, ["running", "asleep", "w"]);
}
