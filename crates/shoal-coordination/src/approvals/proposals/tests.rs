use super::*;
use shoal_forge_types::conventions::labels::change::LabelColor;
use shoal_protocol::approvals::Target;

#[test]
fn decisions_take_only_the_details_that_apply() {
    let edit = ProposalDecision {
        title: Some("Fix".into()),
        body: Some(String::new()),
        ..ProposalDecision::default()
    };
    let duplicate = ProposalDecision {
        reason: Some("Known".into()),
        duplicate_of: Some(Duplicate::Issue("12".parse().unwrap())),
        ..ProposalDecision::default()
    };
    assert!(edit.validate(&Target::PrOpen, true).is_ok());
    assert!(edit.validate(&Target::IssueOpen, false).is_err());
    assert!(duplicate.validate(&Target::IssueOpen, false).is_ok());
    assert!(duplicate.validate(&Target::IssueOpen, true).is_err());
    assert!(duplicate.validate(&Target::PrOpen, false).is_err());
    let blank = ProposalDecision {
        title: Some(" ".into()),
        ..ProposalDecision::default()
    };
    assert!(blank.validate(&Target::IssueOpen, true).is_err());
}

#[test]
fn only_an_approved_label_proposal_takes_a_name_color_or_description() {
    let label = ProposalDecision {
        name: Some("type/defect".into()),
        color: Some(LabelColor::parse("d73a4a").unwrap()),
        description: Some(String::new()),
        ..ProposalDecision::default()
    };
    assert!(label.validate(&Target::LabelChange, true).is_ok());
    assert!(label.validate(&Target::LabelChange, false).is_err());
    assert!(label.validate(&Target::IssueOpen, true).is_err());
    let titled = ProposalDecision {
        title: Some("Fix".into()),
        ..ProposalDecision::default()
    };
    assert!(titled.validate(&Target::LabelChange, true).is_err());
    let blank = ProposalDecision {
        name: Some(" ".into()),
        ..ProposalDecision::default()
    };
    assert!(blank.validate(&Target::LabelChange, true).is_err());
}

fn pull_from(branch: &str) -> ApprovalRequest {
    use crate::approvals::ApprovalRequestExt;
    use shoal_protocol::approvals::{PullSpecification, Specification};
    use shoal_protocol::config::repo::Lifetime;
    let pull = PullSpecification {
        pull: Box::new(shoal_forge_types::items::create::NewPull {
            head: "review-topic".into(),
            ..Default::default()
        }),
        commit: "a".repeat(40).into(),
        branch: branch.into(),
        agent: None,
        follow_up: None,
        push: None,
    };
    ApprovalRequest::new(
        &"space".into(),
        Target::PrOpen,
        PR,
        Specification::Pull(pull),
        Lifetime::Lease,
        None,
    )
}

#[test]
fn a_pr_proposal_from_a_renamed_branch_is_a_new_one() {
    assert!(same_pull(&pull_from("topic"), &pull_from("topic")));
    assert!(!same_pull(&pull_from("topic"), &pull_from("fix")));
}

#[test]
fn only_identical_blockers_reuse_the_issue_proposal() {
    use crate::approvals::ApprovalRequestExt;
    use shoal_protocol::config::repo::Lifetime;
    let proposal = |blockers: &[&str]| {
        let specification = serde_json::json!({
            "issue": {"title": "Release", "body": "", "labels": []},
            "link": false,
            "blockers": blockers,
        });
        ApprovalRequest::new(
            &"space".into(),
            Target::IssueOpen,
            "issue",
            serde_json::from_value(specification).unwrap(),
            Lifetime::Lease,
            None,
        )
    };
    let issue = proposal(&["12"]);
    assert!(same_issue(&issue, &proposal(&["12"])));
    assert!(!same_issue(&issue, &proposal(&[])));
    assert!(!same_issue(&issue, &proposal(&["13"])));
}
