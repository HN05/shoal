use super::*;
use crate::model::{LinkedItem, StartingCommit};
use crate::state::WorkspaceState;

const PULL: &str = "https://forge.example/team/repo/pulls/9";

/// A workspace at a commit made for `made_for`, with PR #9 assigned when
/// `assigned`.
fn at_commit(made_for: Option<MadeFor>, assigned: bool) -> Workspace {
    let head = Head::Commit(StartingCommit {
        commit: "a".repeat(40).into(),
        made_for,
    });
    let mut workspace = Workspace::new_record(
        "repo".into(),
        "work".into(),
        "/work".into(),
        head,
        WorkspaceState::Ready,
    );
    if assigned {
        workspace.links.prs.push(LinkedItem {
            url: PULL.parse().unwrap(),
            title: None,
        });
    }
    workspace
}

#[test]
fn only_a_workspace_at_its_assigned_prs_head_takes_that_head() {
    let pr = || Some(MadeFor::Pr(PullNumber::new(9)));
    assert_eq!(
        pull_head_number(&at_commit(pr(), true)).ok(),
        Some(PullNumber::new(9))
    );
    let unassigned = pull_head_number(&at_commit(pr(), false)).unwrap_err();
    assert!(
        format!("{unassigned:#}").contains("shoal link pr9 assigned"),
        "{unassigned:#}"
    );
    let at_ref = at_commit(Some(MadeFor::Ref("main".into())), true);
    for workspace in [at_ref, at_commit(None, true)] {
        let refused = pull_head_number(&workspace).unwrap_err();
        assert!(
            format!("{refused:#}").contains("not at a fork PR's head"),
            "{refused:#}"
        );
    }
}

/// PR #9 from the fork `someone/repo`'s `main`.
fn pull() -> PullRequest {
    PullRequest {
        number: PullNumber::new(9),
        title: "Fix".into(),
        url: PULL.parse().unwrap(),
        labels: Vec::new(),
        head: "main".into(),
        base: "main".into(),
        head_commit: None,
        fork: true,
        head_ref: None,
        head_repository: Some("someone/repo".into()),
        maintainer_edits: Some(true),
    }
}

fn refusal(pull: PullRequest) -> String {
    let branch = "pr-9".into();
    let error = fork_head(&pull, &branch, "b".repeat(40).into()).unwrap_err();
    format!("{error:#}")
}

#[test]
fn a_fork_head_takes_pushes_only_where_the_pr_lets_maintainers_push() {
    let head = fork_head(&pull(), &"pr-9".into(), "b".repeat(40).into()).unwrap();
    assert_eq!(
        (
            head.remote.as_str(),
            head.url.as_str(),
            head.branch.as_str()
        ),
        ("pr-9", "https://forge.example/someone/repo.git", "main")
    );
    for edits in [Some(false), None] {
        let refused = refusal(PullRequest {
            maintainer_edits: edits,
            ..pull()
        });
        assert!(refused.contains(OWN_BRANCH), "{refused}");
    }
    let deleted = refusal(PullRequest {
        head_repository: None,
        ..pull()
    });
    assert!(deleted.contains("pr9's fork was deleted"), "{deleted}");
    let own = refusal(PullRequest {
        fork: false,
        ..pull()
    });
    assert!(own.contains("branch of this repository"), "{own}");
}
