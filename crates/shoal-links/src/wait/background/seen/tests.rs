use super::*;

fn workspace() -> PolledSpace {
    PolledSpace {
        id: SpaceId::from("fix"),
        repository: Some(RepositoryId::from("repo")),
        branch: true,
    }
}

fn conflict() -> Conflict {
    Conflict {
        pr: "https://forge.example/team/repo/pulls/1".parse().unwrap(),
        head: "a".repeat(40).parse().unwrap(),
    }
}

#[test]
fn everything_seen_follows_up_with_each_call_in_order() {
    let seen = Seen {
        merged: true,
        changed_draft: true,
        lost_assignee: true,
        conflicts: vec![conflict()],
    };
    let id = SpaceId::from("fix");
    let expected = FollowUps::call(FollowUp::SyncRepository(RepositoryId::from("repo")))
        .then(FollowUp::PublishProgress(id.clone()))
        .then(FollowUp::SettleAgents(id.clone()))
        .then(FollowUp::CancelConflictingRuns(id, vec![conflict()]));
    assert_eq!(seen.follow_ups(&workspace()), expected);
}

#[test]
fn nothing_seen_follows_up_with_nothing() {
    let follow_ups = Seen::default().follow_ups(&workspace());
    assert_eq!(follow_ups, FollowUps::default());
}

#[test]
fn a_merge_in_a_space_without_a_repository_syncs_nothing() {
    let space = PolledSpace {
        repository: None,
        ..workspace()
    };
    let seen = Seen {
        merged: true,
        ..Seen::default()
    };
    assert_eq!(seen.follow_ups(&space), FollowUps::default());
}

#[test]
fn a_conflict_in_a_space_without_a_branch_cancels_nothing() {
    let space = PolledSpace {
        branch: false,
        ..workspace()
    };
    let seen = Seen {
        conflicts: vec![conflict()],
        ..Seen::default()
    };
    assert_eq!(seen.follow_ups(&space), FollowUps::default());
}
