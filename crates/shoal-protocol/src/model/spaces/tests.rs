use super::*;
use crate::space_names::SpaceSelector;
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;

/// A ready workspace `id` on the branch `id`.
fn workspace(id: &str) -> Workspace {
    serde_json::from_value(serde_json::json!({
        "id": id,
        "repository_id": "repo",
        "name": id,
        "path": format!("/{id}"),
        "branch": id,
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
        "workdir": {"kind": "checkout", "path": "/repo"}, 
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

/// A space's JSON gives its repository and the worktree's fields beside its
/// own, and no kind; a workspace reads only a space with both.
#[test]
fn a_workspace_and_a_space_without_a_worktree_read_back_as_they_were() {
    let workspace = serde_json::to_value(workspace("w1")).unwrap();
    assert_eq!(
        (&workspace["repository_id"], &workspace["path"]),
        (&"repo".into(), &"/w1".into())
    );
    assert_eq!(workspace.get("kind"), None, "{workspace}");
    let chat = serde_json::to_value(chat("c1")).unwrap();
    assert_eq!(chat["repository_id"], "repo");
    assert_eq!((chat.get("kind"), chat.get("path")), (None, None), "{chat}");

    let workspace: Space = serde_json::from_value(workspace).unwrap();
    let workspace = workspace.into_workspace().unwrap();
    assert_eq!(workspace.path, std::path::Path::new("/w1"));
    assert_eq!(workspace.repository_id(), &RepositoryId::from("repo"));
    assert!(serde_json::from_value::<Workspace>(chat.clone()).is_err());
    let chat: Space = serde_json::from_value(chat).unwrap();
    assert!(chat.worktree().is_none());
    assert_eq!(chat.repository_id(), Some(&RepositoryId::from("repo")));
    assert_eq!(chat.agent, Some("claude".into()));
}

/// A worktree that fails to decode, or lacks a field it always gives, is
/// refused rather than read as a space without one.
#[test]
fn a_malformed_worktree_is_refused() {
    let workspace = serde_json::to_value(workspace("w1")).unwrap();
    let mut unknown = workspace.clone();
    unknown["state"] = "melting".into();
    let mut partial = workspace;
    partial.as_object_mut().unwrap().remove("path");
    for (case, json) in [("unknown state", unknown), ("no path", partial)] {
        let read = serde_json::from_value::<Space>(json);
        assert!(read.is_err(), "{case}: {read:?}");
    }
}

/// A space without a repository reads back without one, and a worktree
/// without a repository is refused.
#[test]
fn a_worktree_needs_a_repository() {
    let mut space = chat("root");
    space.repository = None;
    let json = serde_json::to_value(&space).unwrap();
    let read: Space = serde_json::from_value(json).unwrap();
    assert_eq!(read.repository_id(), None);
    assert!(read.into_workspace().is_err());
    let mut orphan = serde_json::to_value(workspace("w1")).unwrap();
    orphan["repository_id"] = serde_json::Value::Null;
    let refused = serde_json::from_value::<Space>(orphan).unwrap_err();
    assert!(
        refused
            .to_string()
            .contains("a worktree belongs to a repository"),
        "{refused}"
    );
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
    let space = |id: &str, worktree: bool| SpaceRef {
        id: id.into(),
        name: id.into(),
        worktree: worktree.then(|| RefWorktree {
            branch: Some(id.into()),
        }),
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
        workspace("opened", vec![space("planning", false)]).into(),
        workspace("grandchild", Vec::new()).into(),
        workspace("other", Vec::new()).into(),
        chat("talk", vec![space("opened", true)]),
        chat("planning", vec![space("grandchild", true)]),
    ]);
    let below: Vec<SpaceId> = (spaces.below(&SpaceId::from("talk")).into_iter())
        .map(|space| space.id)
        .collect();
    assert_eq!(below, ["opened", "planning", "grandchild"]);
    assert!(spaces.below(&SpaceId::from("other")).is_empty());
}

/// A reference names the worktree its space owns beside its ID and name,
/// with the worktree's branch when it has one.
#[test]
fn a_space_reference_keeps_its_json() {
    for wire in [
        r#"{"id":"w","name":"fix","worktree":{"branch":"fix-x"}}"#,
        r#"{"id":"d","name":"pinned","worktree":{}}"#,
        r#"{"id":"c","name":"plan"}"#,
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
