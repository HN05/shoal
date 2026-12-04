use super::*;
use crate::model::{Space, SpaceRepository};

/// A workspace's JSON holds its branch or its starting commit, never both
/// nor a null branch, and reads back as it was.
#[test]
fn a_workspace_serializes_its_head_as_one_of_branch_and_at() {
    let at = StartingCommit {
        commit: "84d4405".into(),
        made_for: Some(MadeFor::Ref("main".into())),
    };
    for head in [Head::Branch("fix-x".into()), Head::Commit(at)] {
        let workspace = Workspace::new_record(
            "repo".into(),
            "work".into(),
            "/work".into(),
            head.clone(),
            WorkspaceState::Ready,
        );
        let json = serde_json::to_value(Space::<Option<SpaceRepository>>::from(workspace)).unwrap();
        let keys = ["branch", "at"].map(|key| json.get(key).is_some());
        assert_eq!(
            keys,
            [head.branch().is_some(), head.at().is_some()],
            "{json}"
        );
        let read: Space = serde_json::from_value(json).unwrap();
        assert_eq!(
            read.into_workspace().ok().map(|read| read.head.clone()),
            Some(head)
        );
    }
}

#[test]
fn the_pr_a_branch_builds_on_counts_while_it_is_assigned() {
    let mut workspace = Workspace::new_record(
        "repo".into(),
        "work".into(),
        "/work".into(),
        Head::Branch("pr-7".into()),
        WorkspaceState::Ready,
    );
    let pull = |number: u64| crate::model::LinkedItem {
        url: format!("https://forge.example/team/repo/pulls/{number}")
            .parse()
            .unwrap(),
        title: None,
    };
    workspace.builds_on = Some(crate::forge::numbers::PullNumber::new(7));
    assert_eq!(workspace.assigned_base_pull(), None);
    workspace.links.prs.push(pull(8));
    assert_eq!(workspace.assigned_base_pull(), None);
    workspace.links.prs.push(pull(7));
    assert_eq!(workspace.assigned_base_pull(), workspace.builds_on);
}
