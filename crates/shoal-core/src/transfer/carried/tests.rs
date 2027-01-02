use super::*;
use crate::transfer::{ManifestExt, PackagedSpaceExt};
use shoal_ids::agent_session_ids::AgentSessionId;

type Ids = (SpaceId, SpaceId);

fn placed(id: &str, parent: &str) -> Ids {
    (id.into(), parent.into())
}

fn carried_with_w1(spaces: &[Ids], carrying: &Carrying) -> Vec<String> {
    let placed: Vec<Placed<'_>> = (spaces.iter())
        .map(|(id, parent)| Placed { id, parent })
        .collect();
    let carried = carried_spaces(&placed, &"w1".into(), carrying);
    carried.iter().map(|id| id.as_str().to_owned()).collect()
}

/// A tree below `w1`, each space listed before its parent.
fn tree() -> Vec<Ids> {
    vec![
        placed("grandchild", "chat"),
        placed("w3", "w2"),
        placed("w2", "w1"),
        placed("chat", "w1"),
        placed("other", SpaceId::ROOT),
    ]
}

#[test]
fn a_space_carries_every_space_below_it_parents_first() {
    let carried = carried_with_w1(&tree(), &Carrying::Subtree);
    assert_eq!(carried, ["w2", "w3", "chat", "grandchild"]);
}

#[test]
fn a_selection_carries_only_its_spaces() {
    let selected = Carrying::Selected(vec!["w2".into(), "w3".into()]);
    assert_eq!(carried_with_w1(&tree(), &selected), ["w2", "w3"]);
    let below_staying = Carrying::Selected(vec!["w3".into()]);
    assert!(carried_with_w1(&tree(), &below_staying).is_empty());
}

#[test]
fn a_carried_space_keeps_its_session_only_where_its_agent_continues_it() {
    let removed: RemovedSpace = serde_json::from_value(serde_json::json!({
        "workspace_id": "c1", "repository_id": "r1", "name": "reading",
        "links": {"issues": [], "prs": [], "opened": [], "related": []},
        "last_sessions": [{"execution": "c1", "agent": "claude", "session": "s1",
            "origin": {"host": "herdr", "place": "tab"}, "mode": "chat"}],
        "parent": shoal_protocol::model::SpaceRef::root(),
        "cause": "manual", "removed_at": 1, "expires_at": 2,
        "mode": "chat",
    }))
    .unwrap();
    let carried = CarriedSpace::of(None, Some("m1".into()), removed);
    assert_eq!(carried.space.record.last_sessions[0].origin, None);
    let manifest = crate::transfer::Manifest {
        remote_url: None,
        space: crate::transfer::PackagedSpace {
            notice_sequence: Default::default(),
            prerequisite: None,
            watches: None,
            bundle: None,
            record: serde_json::from_value(serde_json::json!({
                "workspace_id": "lead", "repository_id": null, "name": "lead",
                "links": {"issues": [], "prs": [], "opened": [], "related": []},
                "parent": shoal_protocol::model::SpaceRef::root(),
                "cause": "manual", "removed_at": 1, "expires_at": 2,
                "mode": "chat",
            }))
            .unwrap(),
            threads: Vec::new(),
            files: Vec::new(),
            heard: Default::default(),
        },
        sessions: None,
        session_files: Vec::new(),
        copy: None,
        carried: vec![carried.clone()],
    };
    let session = |machine| {
        let sessions = manifest.carried_sessions_on(&carried, Some(machine), None);
        let chat = carried.space.record_with(sessions);
        (chat.last_sessions.first()).and_then(|last| last.session.clone())
    };

    let s1: AgentSessionId = "s1".into();
    assert_eq!(session("m1"), Some(s1));
    assert_eq!(session("m2"), None);
    let counts: Vec<usize> = (manifest.each_space_sessions())
        .map(|sessions| sessions.reported().count())
        .collect();
    assert_eq!(counts, [0, 1]);
}
