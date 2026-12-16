use super::*;

const PR: &str = "https://forge.example/team/repo/pulls/1";

fn workspace() -> PolledSpace {
    PolledSpace {
        id: SpaceId::from("fix"),
        name: SpaceName::from("Fix".to_owned()),
        repository: Some(RepositoryId::from("repo")),
        branch: true,
        own_agent: true,
    }
}

fn ended(end: PrEnd) -> Seen {
    Seen {
        ended: vec![(PR.to_owned(), end)],
        ..Seen::default()
    }
}

fn conflict() -> Conflict {
    Conflict {
        pr: PR.parse().unwrap(),
        head: "a".repeat(40).parse().unwrap(),
    }
}

fn head() -> PolledHead {
    PolledHead {
        pr: PR.parse().unwrap(),
        head: "a".repeat(40).parse().unwrap(),
        local_branch: None,
        checks: Vec::new(),
    }
}

#[test]
fn everything_seen_follows_up_with_each_call_in_order() {
    let seen = Seen {
        merged: true,
        changed_draft: true,
        lost_assignee: true,
        conflicts: vec![conflict()],
        ended: vec![(PR.to_owned(), PrEnd::Merged)],
        heads: vec![head()],
    };
    let id = SpaceId::from("fix");
    let expected = FollowUps::call(FollowUp::SyncRepository(RepositoryId::from("repo")))
        .then(FollowUp::PublishProgress(id.clone()))
        .then(FollowUp::SettleAgents(id.clone()))
        .then(FollowUp::CancelConflictingRuns(
            id.clone(),
            vec![conflict()],
        ))
        .then(FollowUp::TellPrEnded(
            workspace().ended(PR.to_owned(), PrEnd::Merged),
        ))
        .then(FollowUp::PostHeadStatuses(id.clone(), vec![head()]))
        .then(FollowUp::SyncReviews(id, vec![head()]));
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

#[test]
fn a_pr_that_closed_in_a_space_with_its_own_agent_tells_its_coordinator() {
    let told = workspace().ended(PR.to_owned(), PrEnd::Closed);
    let expected = FollowUps::call(FollowUp::TellPrEnded(told));
    assert_eq!(ended(PrEnd::Closed).follow_ups(&workspace()), expected);
}

#[test]
fn a_pr_that_ended_in_a_space_without_its_own_agent_tells_nobody() {
    // Its coordinator receives the PR's activity itself.
    let space = PolledSpace {
        own_agent: false,
        ..workspace()
    };
    let seen = ended(PrEnd::Closed);
    assert_eq!(seen.follow_ups(&space), FollowUps::default());
}
