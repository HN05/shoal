use super::*;
use crate::{
    model::{Protection, Workspace},
    state::WorkspaceState,
};

const ANY: Asked<'static> = Asked {
    agent: None,
    named: false,
    own: None,
};

fn space(name: &str) -> Space {
    Space::from(Workspace::new_record(
        "repository".into(),
        name.into(),
        name.into(),
        crate::model::Head::Branch(name.into()),
        WorkspaceState::Ready,
    ))
}

fn running(space: &Space, agent: Option<&str>) -> RunningAgent {
    RunningAgent {
        execution: format!("{}-execution", space.name).into(),
        space_id: space.id.clone(),
        agent: agent.map(Into::into),
        restorable: true,
        state: None,
        interrupted: false,
        origin: None,
        stopped: None,
        restarted_from: Vec::new(),
    }
}

fn names(spaces: &[Target]) -> Vec<&str> {
    spaces.iter().map(|space| space.name.as_str()).collect()
}

fn machine(name: &str, connected: bool) -> Member {
    serde_json::from_value(serde_json::json!({
        "id": name, "number": 1, "kind": "machine", "name": name, "joined_at": 0,
        "last_seen": 0, "connected": connected, "hub": false,
    }))
    .unwrap()
}

fn listed(name: &str, running: Option<&str>, machine: &Member) -> (Listed, Member) {
    let listed = serde_json::from_value(serde_json::json!({
        "machine": machine.id,
        "id": name,
        "number": 7,
        "name": name,
        "status": "working",
        "running": running,
        "parent": shoal_ids::space_ids::SpaceId::ROOT, "reported_at": 0,
        "worktree": {},
    }));
    (listed.unwrap(), machine.clone())
}

fn elsewhere(elsewhere: Vec<(Listed, Member)>, agent: Option<&str>, named: bool) -> Selection {
    let mut selection = select(Vec::new(), &[], ANY);
    let agent = agent.map(Agent::from);
    select_elsewhere(&mut selection, elsewhere, agent.as_ref(), named);
    selection
}

fn skipped_names(selection: &Selection) -> Vec<&str> {
    (selection.skipped.iter())
        .map(|skipped| skipped.space.as_str())
        .collect()
}

#[test]
fn another_machine_s_spaces_go_by_the_agent_it_reports_running_unless_named() {
    let desk = machine("desk", true);
    let spaces = || {
        vec![
            listed("claude", Some("claude"), &desk),
            listed("codex", Some("codex"), &desk),
            listed("idle", None, &desk),
        ]
    };
    assert_eq!(
        names(&elsewhere(spaces(), None, false).spaces),
        ["claude", "codex"]
    );
    let claude = elsewhere(spaces(), Some("claude"), false);
    assert_eq!(names(&claude.spaces), ["claude"]);
    assert!(claude.skipped.is_empty());
    // Named, each goes to its machine, whose daemon applies the filter.
    let named = elsewhere(spaces(), Some("claude"), true);
    assert_eq!(names(&named.spaces), ["claude", "codex", "idle"]);
    assert!(named.skipped.is_empty());
}

#[test]
fn an_offline_machine_s_spaces_are_skipped_unless_named() {
    let laptop = machine("laptop", false);
    let spaces = || vec![listed("away", Some("claude"), &laptop)];
    let selected = elsewhere(spaces(), None, false);
    assert!(selected.spaces.is_empty());
    assert_eq!(skipped_names(&selected), ["away"]);
    assert_eq!(selected.skipped[0].machine.as_deref(), Some("laptop"));
    assert!(
        selected.skipped[0].reason.contains("laptop is offline"),
        "{}",
        selected.skipped[0].reason
    );
    // A named one goes to the daemon, which refuses it at once, naming
    // the machine.
    assert_eq!(names(&elsewhere(spaces(), None, true).spaces), ["away"]);
}

#[test]
fn without_names_only_spaces_that_may_run_the_agent_shoal_did_not_stop_are_selected() {
    let [claude, codex, idle, stopped, gone, mixed] =
        ["claude", "codex", "idle", "stopped", "gone", "mixed"].map(space);
    let mut protected = running(&stopped, Some("claude"));
    protected.stopped = Some(Protection {
        cause: shoal_protocol::agent_ends::EndCause::Pressure {
            load: shoal_protocol::agent_ends::Load::Memory,
            reading: None,
        },
        between_turns: false,
    });
    let agents = [
        running(&claude, Some("claude")),
        running(&codex, Some("codex")),
        protected,
        // A wrapper that is gone may have run any agent.
        running(&gone, None),
        // The daemon picks the connected agent, and restarts none.
        running(&mixed, None),
        running(&mixed, Some("codex")),
    ];
    let spaces = vec![claude, codex, idle, stopped, gone, mixed];
    let selection = select(
        spaces,
        &agents,
        Asked {
            agent: Some(&"claude".into()),
            ..ANY
        },
    );
    assert_eq!(names(&selection.spaces), ["claude", "gone", "mixed"]);
    assert!(selection.skipped.is_empty());
}

#[test]
fn named_spaces_go_to_the_daemon_whatever_agent_they_run() {
    let [claude, codex, idle] = ["claude", "codex", "idle"].map(space);
    let agents = [
        running(&claude, Some("claude")),
        running(&codex, Some("codex")),
    ];
    let only = select(
        vec![claude, codex, idle],
        &agents,
        Asked {
            agent: Some(&"claude".into()),
            named: true,
            own: None,
        },
    );
    assert_eq!(names(&only.spaces), ["claude", "codex", "idle"]);
    assert!(only.skipped.is_empty());
}

#[test]
fn a_space_keeps_the_places_of_all_its_agents() {
    let mixed = space("mixed");
    let place =
        |id: &str| crate::sessions::Origin::created(crate::sessions::HostName::Zmx, id.into());
    let mut gone = running(&mixed, None);
    gone.origin = Some(place("old"));
    let mut codex = running(&mixed, Some("codex"));
    codex.origin = Some(place("new"));
    let selection = select(vec![mixed.clone()], &[gone, codex], ANY);
    assert_eq!(selection.places[&mixed.id], [place("old"), place("new")]);
}

#[test]
fn an_agent_s_own_space_goes_to_the_daemon_though_no_agent_is_listed_there() {
    let [own, other] = ["own", "other"].map(space);
    let asked = Asked {
        own: Some(&own.id.clone()),
        ..ANY
    };
    let selection = select(vec![own, other], &[], asked);
    assert_eq!(names(&selection.spaces), ["own"]);
}
