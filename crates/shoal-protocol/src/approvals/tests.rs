use shoal_ids::space_ids::SpaceId;

use super::*;
use crate::agent::Agent;

/// The match makes a new kind fail to compile until it is listed here.
fn every_kind() -> Vec<(Target, bool)> {
    let kinds = vec![
        (
            Target::Resource {
                scope: Scope::Global,
                pool: "devices".into(),
            },
            false,
        ),
        (Target::Port("web".into()), false),
        (Target::Simulator, false),
        (Target::Secret("token".into()), false),
        (Target::Merge, false),
        (Target::Unmerge, false),
        (Target::IssueOpen, true),
        (Target::PrOpen, true),
        (Target::Push, true),
        (Target::LabelChange, true),
        (Target::Hold("review".into()), false),
        (Target::Action(PermissionKey::Admin), false),
    ];
    for (target, _) in &kinds {
        match target {
            Target::Resource { .. }
            | Target::Port(_)
            | Target::Simulator
            | Target::Secret(_)
            | Target::Merge
            | Target::Unmerge
            | Target::IssueOpen
            | Target::PrOpen
            | Target::Push
            | Target::LabelChange
            | Target::Hold(_)
            | Target::Action(_) => {}
        }
    }
    kinds
}

#[test]
fn only_issue_pr_push_and_label_requests_are_proposals() {
    for (target, proposal) in every_kind() {
        assert_eq!(target.is_proposal(), proposal, "{target}");
    }
}

#[test]
fn every_request_but_a_hold_needs_a_grant() {
    for (target, _) in every_kind() {
        let hold = matches!(target, Target::Hold(_));
        assert_eq!(target.needs_grant(), !hold, "{target}");
    }
}

fn push() -> PushSpecification {
    PushSpecification {
        remote: "origin".into(),
        url: None,
        destination: "refs/heads/topic".into(),
        commit: Some("abc".into()),
        replaces: None,
        source: None,
        agent: Some(Agent::unchecked("claude".into())),
    }
}

fn pull(push: Option<PushSpecification>) -> PullSpecification {
    PullSpecification {
        pull: Box::new(NewPull {
            title: "Fix login".into(),
            body: String::new(),
            head: "topic".into(),
            head_repository: None,
            base: "main".into(),
            draft: false,
            labels: Vec::new(),
            reviewers: Vec::new(),
            assignees: Vec::new(),
            milestone: None,
            attachments: Vec::new(),
        }),
        commit: "abc".into(),
        branch: "topic".into(),
        agent: None,
        follow_up: None,
        push,
    }
}

fn request(target: Target, specification: Specification) -> ApprovalRequest {
    ApprovalRequest {
        number: ItemNumber::default(),
        key: String::new(),
        space_id: SpaceId::from("owner"),
        space: None,
        space_removed: false,
        repository_id: None,
        target,
        name: "topic".into(),
        specification,
        lifetime: Lifetime::Workspace,
        reason: String::new(),
        status: DecisionStatus::Pending,
        created_at: crate::time::UnixTime::now(),
        decided_at: None,
        active: true,
        routed: false,
        decider: None,
        decidable: false,
        url: None,
        warnings: Vec::new(),
        operation: None,
        gate: None,
        order: 0,
        passage: Default::default(),
    }
}

#[test]
fn a_push_request_runs_its_push() {
    let request = request(Target::Push, Specification::Push(push()));
    assert_eq!(request.pending_push(), Some(&push()));
}

#[test]
fn a_pr_proposal_runs_the_push_it_waits_for() {
    let request = request(Target::PrOpen, Specification::Pull(pull(Some(push()))));
    assert_eq!(request.pending_push(), Some(&push()));
}

#[test]
fn a_pr_proposal_of_a_pushed_branch_runs_no_push() {
    let request = request(Target::PrOpen, Specification::Pull(pull(None)));
    assert_eq!(request.pending_push(), None);
}

#[test]
fn other_requests_run_no_push() {
    let issue = request(
        Target::IssueOpen,
        Specification::Issue(IssueSpecification {
            issue: NewIssue::default(),
            repository: None,
            link: false,
            workspace: None,
            agent: None,
            blockers: Vec::new(),
            duplicates: Vec::new(),
            follow_up: None,
        }),
    );
    let hold = request(
        Target::Hold("review".into()),
        Specification::Hold(HoldSpecification {
            hold: "review".into(),
        }),
    );
    for request in [issue, hold] {
        assert_eq!(request.pending_push(), None, "{}", request.target);
    }
}

#[test]
fn a_push_by_another_agent_is_the_same_push() {
    let other = PushSpecification {
        source: None,
        agent: Some(Agent::unchecked("codex".into())),
        ..push()
    };
    assert!(push().is_same_push(&other));
}

#[test]
fn a_push_to_another_remote_is_another_push() {
    let other = PushSpecification {
        remote: "fork".into(),
        ..push()
    };
    assert!(!push().is_same_push(&other));
}

#[test]
fn a_push_to_one_url_of_the_remote_is_another_push() {
    let other = PushSpecification {
        url: Some("https://mirror.example/repo.git".into()),
        ..push()
    };
    assert!(!push().is_same_push(&other));
}

#[test]
fn a_push_to_another_ref_is_another_push() {
    let other = PushSpecification {
        destination: "refs/heads/other".into(),
        ..push()
    };
    assert!(!push().is_same_push(&other));
}

#[test]
fn a_push_of_another_commit_is_another_push() {
    let other = PushSpecification {
        commit: Some("def".into()),
        ..push()
    };
    assert!(!push().is_same_push(&other));
}

#[test]
fn a_deletion_of_the_ref_is_another_push() {
    let other = PushSpecification {
        commit: None,
        ..push()
    };
    assert!(!push().is_same_push(&other));
}

#[test]
fn a_forced_push_is_another_push_than_a_fast_forward() {
    let forced = PushSpecification {
        replaces: Some("old".into()),
        source: None,
        ..push()
    };
    assert!(!push().is_same_push(&forced));
}

#[test]
fn forced_pushes_over_different_commits_are_different_pushes() {
    let forced = |replaces: &str| PushSpecification {
        replaces: Some(replaces.into()),
        source: None,
        ..push()
    };
    assert!(forced("old").is_same_push(&forced("old")));
    assert!(!forced("old").is_same_push(&forced("")));
}

#[test]
fn a_push_from_another_workspace_branch_is_another_push() {
    let from = |branch: &str| PushSpecification {
        source: Some(branch.into()),
        ..push()
    };
    assert!(!from("topic").is_same_push(&from("fix")));
}

fn outside(spaces: &[&SpaceId]) -> anyhow::Result<()> {
    outside_under(Question::Control, spaces)
}

fn outside_under(question: Question, spaces: &[&SpaceId]) -> anyhow::Result<()> {
    let asking = |space: &&SpaceId| Asking {
        question,
        reached: (*space).clone().into(),
    };
    Err(OutsideReach {
        asking: spaces.iter().map(asking).collect(),
        message: "outside".into(),
    }
    .into())
}

fn spaces(result: anyhow::Result<()>) -> Option<Vec<SpaceId>> {
    let refused = result.err()?.downcast::<OutsideReach>().ok()?;
    Some(
        refused
            .asking
            .into_iter()
            .filter_map(|asking| asking.space().cloned())
            .collect(),
    )
}

#[test]
fn outside_refusals_join_together() {
    let (a, b) = (SpaceId::generate(), SpaceId::generate());
    let joined = OutsideReach::together([outside(&[&a]), outside(&[&b, &a])]);
    assert_eq!(spaces(joined), Some(vec![a.clone(), b]));
    assert_eq!(
        spaces(OutsideReach::together([Ok(()), outside(&[&a])])),
        Some(vec![a])
    );
}

#[test]
fn outside_refusals_join_under_every_question() {
    let (a, b) = (SpaceId::generate(), SpaceId::generate());
    let joined = OutsideReach::together([
        outside_under(Question::Read, &[&a]),
        outside_under(Question::Control, &[&b, &a]),
    ]);
    let refused = joined.unwrap_err().downcast::<OutsideReach>().unwrap();
    let asked = |question, space: &SpaceId| Asking {
        question,
        reached: space.clone().into(),
    };
    let expected = [
        asked(Question::Read, &a),
        asked(Question::Control, &b),
        asked(Question::Control, &a),
    ];
    assert_eq!(refused.asking, expected);
}

#[test]
fn another_refusal_wins_over_outside_spaces() {
    let a = SpaceId::generate();
    for joined in [
        OutsideReach::together([outside(&[&a]), Err(anyhow::anyhow!("missing"))]),
        OutsideReach::together([Err(anyhow::anyhow!("missing")), outside(&[&a])]),
    ] {
        let error = joined.unwrap_err();
        assert!(error.downcast_ref::<OutsideReach>().is_none(), "{error:#}");
    }
}

#[test]
fn a_check_alongside_others_keeps_its_value_or_joins_their_refusals() {
    let (a, b) = (SpaceId::generate(), SpaceId::generate());
    assert_eq!(OutsideReach::alongside(Ok(1), [Ok(())]).unwrap(), 1);
    let refused = OutsideReach::alongside(outside(&[&a]).map(|()| 1), [outside(&[&b])]);
    assert_eq!(spaces(refused.map(drop)), Some(vec![a.clone(), b.clone()]));
    let refused = OutsideReach::alongside(Ok(1), [outside(&[&b])]);
    assert_eq!(spaces(refused.map(drop)), Some(vec![b]));
}

#[test]
fn a_grant_takes_its_key_but_never_reach_as_a_whole() {
    let grant = |key| Grant {
        key: Some(key),
        ..Grant::default()
    };
    assert!(grant(PermissionKey::Merge).takes(PermissionKey::Merge));
    assert!(!grant(PermissionKey::Merge).takes(PermissionKey::Admin));
    assert!(!grant(PermissionKey::ControlAnySpace).takes(PermissionKey::ControlAnySpace));
    assert!(!grant(PermissionKey::ReadAnySpace).takes(PermissionKey::ReadAnySpace));
}

#[test]
fn the_gate_decides_only_a_pending_request_it_has() {
    let deciding = ApprovalRequest {
        gate: Some(GateStep::Deciding),
        ..request(Target::Push, Specification::Push(push()))
    };
    assert!(deciding.gate_decides());
    let approved = ApprovalRequest {
        status: DecisionStatus::Approved,
        ..deciding.clone()
    };
    assert!(!approved.gate_decides());
    let escalated = ApprovalRequest {
        gate: Some(GateStep::Escalated {
            reason: "release".into(),
            rule: "releases".into(),
        }),
        ..deciding
    };
    assert!(!escalated.gate_decides());
}

#[test]
fn a_push_another_party_started_takes_its_request_off_the_gate() {
    let mut pushing = ApprovalRequest {
        gate: Some(GateStep::Deciding),
        ..request(Target::Push, Specification::Push(push()))
    };
    pushing.start_push("push".into());
    assert_eq!(pushing.operation.as_deref(), Some("push"));
    assert!(!pushing.gate_decides());
    assert!(pushing.waits_for_user());

    let mut allowed = ApprovalRequest {
        gate: Some(GateStep::Allowed),
        ..request(Target::Push, Specification::Push(push()))
    };
    allowed.start_push("push".into());
    assert_eq!(allowed.gate, Some(GateStep::Allowed));
}

/// A space asked for keeps the shape it had before worktrees could be,
/// and a worktree names itself by its own field.
#[test]
fn asking_names_a_space_or_a_worktree_by_its_own_field() {
    let space = Asking {
        question: Question::Read,
        reached: SpaceId::from("s".to_owned()).into(),
    };
    let worktree = Asking {
        question: Question::Control,
        reached: shoal_ids::worktree_ids::WorktreeId::from("w".to_owned()).into(),
    };
    let shown = serde_json::to_value([&space, &worktree]).unwrap();
    assert_eq!(
        shown,
        serde_json::json!([
            {"question": "read", "space": "s"},
            {"question": "control", "worktree": "w"},
        ])
    );
    let read: Vec<Asking> = serde_json::from_value(shown).unwrap();
    assert_eq!(read, [space, worktree]);
}

/// An approval takes its space or worktree under its own question, and
/// dropping a question's takes leaves the other's.
#[test]
fn a_grant_takes_spaces_and_worktrees_under_each_question() {
    let worktree = shoal_ids::worktree_ids::WorktreeId::from("w".to_owned());
    let mut grant = Grant::default();
    grant.take(Question::Read, worktree.clone().into());
    grant.take(Question::Control, SpaceId::from("s".to_owned()).into());
    assert_eq!(grant.worktrees(Question::Read), [worktree]);
    assert!(grant.worktrees(Question::Control).is_empty());
    assert!(grant.takes_any(Question::Read) && grant.takes_any(Question::Control));
    grant.drop_taken(Question::Read);
    assert!(!grant.takes_any(Question::Read));
    assert!(grant.takes_any(Question::Control));
}

#[test]
fn an_approver_edit_of_a_label_edit_keeps_what_the_approver_leaves_out() {
    let label = |name: &str| Label {
        name: name.into(),
        description: "Bugs".into(),
        color: "#d73a4a".into(),
        exclusive: false,
        source: crate::forge::conventions::labels::LabelSource::Repository,
    };
    let current = Identified {
        id: crate::forge::numbers::LabelId::new(4),
        label: label("type/bug"),
    };
    let edit = LabelEdit {
        name: Some("type/defect".into()),
        description: Some("Defects".into()),
        ..LabelEdit::default()
    };
    let specification = Specification::Label(LabelSpecification {
        repository: "https://forge.example/team/repo".into(),
        change: ProposedLabelChange::Edit { current, edit },
        result: Some(label("type/defect")),
        agent: None,
    });
    let mut edited = request(Target::LabelChange, specification);
    edited.edit(&ProposalDecision {
        color: Some(LabelColor::parse("0052cc").unwrap()),
        description: Some(String::new()),
        ..ProposalDecision::default()
    });
    let Some(ProposedLabelChange::Edit { edit, .. }) =
        edited.proposed_label().map(|label| &label.change)
    else {
        panic!("{:?}", edited.specification);
    };
    let expected = LabelEdit {
        name: Some("type/defect".into()),
        color: Some(LabelColor::parse("0052cc").unwrap()),
        description: Some(String::new()),
        exclusive: None,
    };
    assert_eq!(*edit, expected);
}
