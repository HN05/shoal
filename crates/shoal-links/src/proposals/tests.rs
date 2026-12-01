use super::*;

fn proposed(branch: Option<&str>) -> PullSpecification {
    PullSpecification {
        pull: Box::default(),
        commit: "a".repeat(40).into(),
        branch: branch.map(BranchName::from),
        agent: None,
        follow_up: None,
        push: None,
    }
}

#[test]
fn a_pr_proposal_holds_only_while_the_workspace_keeps_its_branch() {
    let topic = BranchName::from("topic");
    assert!(from_branch(&proposed(Some("topic")), &topic));
    assert!(!from_branch(&proposed(Some("topic")), &"fix".into()));
    // A proposal that names no branch leaves the head to decide.
    assert!(from_branch(&proposed(None), &topic));
}
