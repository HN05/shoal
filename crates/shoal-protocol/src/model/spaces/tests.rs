use super::*;
use crate::space_names::SpaceSelector;
use shoal_ids::space_ids::SpaceId;

/// A ready workspace `id` on the branch `id`.
fn workspace(id: &str) -> Workspace {
    serde_json::from_value(serde_json::json!({
        "id": id,
        "repository_id": "repo",
        "name": id,
        "path": format!("/{id}"),
        "branch": id,
        "kind": "workspace",
        "state": "ready",
        "started_at": 1,
        "checkout": {"state": "created", "base": {"commit": "abc"}, "git_dir": format!("/admin/{id}")},
        "space_state": {"presence": {"state": "ready"}, "agent": {"state": "none"}, "work": {"blocked": false}, "retention": []},
        "workdir": {"kind": "worktree", "path": format!("/{id}"),
                    "workspace": {"id": id, "name": id, "branch": id}},
    }))
    .unwrap()
}

/// A chat `id` in the repository's checkout.
fn chat(id: &str) -> Space {
    serde_json::from_value(serde_json::json!({
        "id": id, "repository_id": "repo", "name": id, "agent": "claude",
        "mode": "chat", "started_at": 1,
        "space_state": {"presence": {"state": "ready"}, "agent": {"state": "none"}, "work": {"blocked": false}, "retention": []},
        "workdir": {"kind": "checkout", "path": "/repo"}, "kind": "chat",
    }))
    .unwrap()
}

#[test]
fn a_task_space_is_no_chat() {
    let mut task = chat("seed");
    task.instead.task = Some(SpaceTask::SeedBuild);
    let spaces = Spaces(vec![chat("notes"), task, workspace("fix").into()]);
    let ids = |chats: Vec<Space>| chats.into_iter().map(|chat| chat.id).collect::<Vec<_>>();
    assert_eq!(ids(spaces.chats()), [SpaceId::from("notes")]);
    assert_eq!(ids(spaces.into_chats()), [SpaceId::from("notes")]);
}

#[test]
fn a_workspace_and_a_chat_read_back_as_spaces_of_their_kind() {
    let workspace = serde_json::to_value(workspace("w1")).unwrap();
    assert_eq!(workspace["kind"], "workspace");
    assert_eq!(workspace["workdir"]["kind"], "worktree");
    assert_eq!(workspace["workdir"]["path"], "/w1");
    let chat = serde_json::to_value(chat("c1")).unwrap();
    assert_eq!(chat["kind"], "chat");
    assert_eq!(chat["workdir"]["kind"], "checkout");

    let workspace: Space = serde_json::from_value(workspace).unwrap();
    assert_eq!(workspace.kind(), SpaceKind::Workspace);
    // A space's own JSON names its kind once and reads back the same.
    let space = serde_json::to_string(&workspace).unwrap();
    assert_eq!(
        space.matches("\"kind\":\"workspace\"").count(),
        1,
        "{space}"
    );
    let workspace: Space = serde_json::from_str(&space).unwrap();
    let workspace = workspace.into_workspace().unwrap();
    assert_eq!(workspace.path, std::path::Path::new("/w1"));
    assert!(serde_json::from_value::<Workspace>(chat.clone()).is_err());
    let chat: Space = serde_json::from_value(chat).unwrap();
    assert!(chat.worktree().is_none());
    assert_eq!(chat.agent, Some("claude".into()));
}

#[test]
fn spaces_find_a_workspace_or_a_running_or_stopped_chat_by_number_or_id() {
    let mut worker = workspace("w1");
    worker.name = "worker".into();
    worker.number = 3.into();
    let chat = |id: &str, number: u32, name: &str| Space {
        number: number.into(),
        name: name.into(),
        ..chat(id)
    };
    let spaces = Spaces(vec![
        worker.into(),
        chat("c1", 1, "talk"),
        chat("c2", 2, "saved"),
    ]);
    let found = |selector: &str| {
        let space = spaces.find(&SpaceSelector::from(selector));
        space.map(|space| space.name.to_owned())
    };
    assert_eq!(found("w1").as_deref(), Some("worker"));
    assert_eq!(found("worker"), None);
    assert_eq!(found("3").as_deref(), Some("worker"));
    assert_eq!(found("c1").as_deref(), Some("talk"));
    assert_eq!(found("2").as_deref(), Some("saved"));
    assert_eq!(found("saved"), None);
    assert_eq!(found("4"), None);
}

#[test]
fn the_spaces_below_a_space_include_those_below_them() {
    let space = |id: &str, kind: SpaceKind| SpaceRef {
        id: id.into(),
        name: id.into(),
        worktree: match kind {
            SpaceKind::Workspace => Some(RefWorktree {
                branch: Some(id.into()),
            }),
            SpaceKind::Chat => None,
        },
    };
    let workspace = |id: &str, children: Vec<SpaceRef>| -> Workspace {
        Workspace {
            children,
            ..workspace(id)
        }
    };
    let chat = |id: &str, children: Vec<SpaceRef>| -> Space {
        Space {
            children,
            ..chat(id)
        }
    };
    let spaces = Spaces(vec![
        workspace("opened", vec![space("planning", SpaceKind::Chat)]).into(),
        workspace("grandchild", Vec::new()).into(),
        workspace("other", Vec::new()).into(),
        chat("talk", vec![space("opened", SpaceKind::Workspace)]),
        chat("planning", vec![space("grandchild", SpaceKind::Workspace)]),
    ]);
    let below: Vec<SpaceId> = (spaces.below(&SpaceId::from("talk")).into_iter())
        .map(|space| space.id)
        .collect();
    assert_eq!(below, ["opened", "planning", "grandchild"]);
    assert!(spaces.below(&SpaceId::from("other")).is_empty());
}

/// A reference names its space's kind beside its ID and name, with a
/// workspace's branch when it has one.
#[test]
fn a_space_reference_keeps_its_json() {
    for wire in [
        r#"{"id":"w","name":"fix","kind":"workspace","branch":"fix-x"}"#,
        r#"{"id":"d","name":"pinned","kind":"workspace"}"#,
        r#"{"id":"c","name":"plan","kind":"chat"}"#,
    ] {
        let reference: SpaceRef = serde_json::from_str(wire).unwrap();
        assert_eq!(serde_json::to_string(&reference).unwrap(), wire);
    }
}

#[test]
fn a_listing_carries_each_spaces_offer_through_its_pages() {
    let offers = [
        (SpaceId::from("w1"), Offer::Accepted),
        (
            SpaceId::from("w2"),
            Offer::Refused {
                reason: "workspace w2 is preparing".into(),
            },
        ),
        (SpaceId::from("w3"), Offer::Lacking),
    ];
    let everywhere = Everywhere {
        offers: offers.iter().cloned().collect(),
        ..Everywhere::default()
    };
    let parts: Vec<EverywherePart> =
        serde_json::from_value(serde_json::to_value(everywhere.into_parts()).unwrap()).unwrap();
    let read = Everywhere::from_parts(parts).unwrap();
    assert_eq!(read.offers, offers.into_iter().collect());
}

/// A workspace's schema takes only a space with a worktree, and a space's
/// takes one with or without.
#[test]
fn a_workspace_s_schema_refuses_a_chat_and_a_space_s_takes_both() {
    let valid = |schema: serde_json::Value, value: &serde_json::Value| {
        jsonschema::validator_for(&schema).unwrap().is_valid(value)
    };
    let workspace_schema = serde_json::to_value(schemars::schema_for!(Workspace)).unwrap();
    let space_schema = serde_json::to_value(schemars::schema_for!(Space)).unwrap();
    let (workspace, chat) = (
        serde_json::to_value(workspace("w1")).unwrap(),
        serde_json::to_value(chat("c1")).unwrap(),
    );
    assert!(valid(workspace_schema.clone(), &workspace));
    assert!(!valid(workspace_schema, &chat));
    assert!(valid(space_schema.clone(), &workspace));
    assert!(valid(space_schema, &chat));
}

#[test]
fn a_list_shows_a_hidden_space_and_lists_it_without_a_worktree_only_when_asked() {
    let mut seed = chat("seed");
    (seed.instead.task, seed.hidden) = (Some(SpaceTask::SeedBuild), true);
    let spaces = Spaces(vec![chat("notes"), seed, workspace("fix").into()]);
    let ids = |hidden| {
        let shown = spaces.clone().shown(hidden).without_worktree();
        shown.into_iter().map(|space| space.id).collect::<Vec<_>>()
    };
    assert_eq!(ids(HiddenSpaces::Left), [SpaceId::from("notes")]);
    let both = [SpaceId::from("notes"), SpaceId::from("seed")];
    assert_eq!(ids(HiddenSpaces::Shown), both);
}
