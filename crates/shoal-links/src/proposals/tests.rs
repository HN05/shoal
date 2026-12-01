use super::*;

fn proposed(branch: &str) -> PullSpecification {
    PullSpecification {
        pull: Box::default(),
        commit: "a".repeat(40).into(),
        branch: branch.into(),
        agent: None,
        follow_up: None,
        push: None,
    }
}

#[test]
fn a_pr_proposal_holds_only_while_the_workspace_keeps_its_branch() {
    let topic = BranchName::from("topic");
    assert!(from_branch(&proposed("topic"), &topic));
    assert!(!from_branch(&proposed("topic"), &"fix".into()));
}
