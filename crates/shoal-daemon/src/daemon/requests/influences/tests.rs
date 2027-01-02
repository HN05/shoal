use super::*;
use shoal_protocol::config::permissions::{PermissionChange, PermissionKey};
use shoal_protocol::model::{AgentRestart, AgentResume};
use shoal_protocol::protocol::AgentChange;
use shoal_protocol::references::WrittenIn;

fn reviewer() -> SpaceSelector {
    "7".parse().unwrap()
}

fn message(to: AlertTarget) -> Operation {
    Operation::Alert(AlertMethod::SendAlert {
        to,
        from: None,
        message: "Look again at the cache".into(),
        attachments: Vec::new(),
        written_in: WrittenIn::HERE,
        wake: false,
    })
}

/// A start of the agent of the reviewer's space, with `change` made to it.
fn start_in(change: impl FnOnce(&mut Launch)) -> Operation {
    let mut launch = Launch {
        in_workspace: Some(SpaceChoice::Space(reviewer())),
        ..Launch::default()
    };
    change(&mut launch);
    Operation::Launch(LaunchMethod::Launch {
        launch: Box::new(launch),
    })
}

fn kind(operation: &Operation) -> Option<InfluenceKind> {
    let influenced = operation.influence()?;
    assert_eq!(influenced.space, &reviewer());
    Some(influenced.kind)
}

#[test]
fn a_message_down_to_a_space_influences_its_agent() {
    let to = AlertTarget::Space { space: reviewer() };
    assert_eq!(kind(&message(to)), Some(InfluenceKind::Message));
    assert_eq!(kind(&message(AlertTarget::Up)), None);
    let set = AlertTarget::Spaces {
        spaces: vec![reviewer()],
    };
    assert_eq!(kind(&message(set)), None, "its handler records each member");
}

#[test]
fn a_start_in_a_space_influences_its_agent_only_when_it_tells_it_something() {
    assert_eq!(kind(&start_in(|_| {})), None);
    let tasked = start_in(|launch| launch.task = vec!["Approve it".into()]);
    assert_eq!(kind(&tasked), Some(InfluenceKind::Task));
    let prompted = start_in(|launch| launch.prompt = Some("Approve it".into()));
    assert_eq!(kind(&prompted), Some(InfluenceKind::Task));
    let forked = start_in(|launch| launch.fork_from = Some(SpaceChoice::Current));
    assert_eq!(kind(&forked), Some(InfluenceKind::Task));
}

#[test]
fn a_restart_or_resume_influences_by_what_it_changes_for_the_agent() {
    let change = Some(PermissionChange {
        dropped: vec![PermissionKey::Push],
        ..PermissionChange::default()
    });
    let restart = |restart| {
        Operation::Agent(AgentMethod::RestartAgent {
            space: reviewer(),
            agent: None,
            restart,
        })
    };
    let now = AgentRestart {
        now: true,
        ..AgentRestart::default()
    };
    assert_eq!(kind(&restart(AgentRestart::default())), None);
    assert_eq!(kind(&restart(now)), None);
    let changed = AgentRestart {
        change: change.clone(),
        ..AgentRestart::default()
    };
    assert_eq!(kind(&restart(changed)), Some(InfluenceKind::Permissions));
    let fresh = AgentRestart {
        fresh: true,
        ..AgentRestart::default()
    };
    assert_eq!(kind(&restart(fresh)), Some(InfluenceKind::Task));
    let prompted = AgentRestart {
        prompt: Some("Check the disk".into()),
        ..AgentRestart::default()
    };
    assert_eq!(kind(&restart(prompted)), Some(InfluenceKind::Task));
    let resume = Operation::Agent(AgentMethod::ResumeAgent {
        space: reviewer(),
        resume: AgentResume {
            change,
            ..AgentResume::default()
        },
    });
    assert_eq!(kind(&resume), Some(InfluenceKind::Permissions));
}

#[test]
fn a_conversion_influences_the_agent_it_restarts() {
    let converted = Operation::Conversion(ConversionMethod::Convert {
        space: reviewer(),
        mode: None,
        agent: AgentChange::default(),
    });
    assert_eq!(kind(&converted), Some(InfluenceKind::Conversion));
}

#[test]
fn an_added_worktree_influences_the_agent_it_may_restart() {
    let added = Operation::Workspace(WorkspaceMethod::AddWorktree {
        space: Some(reviewer()),
        repository: None,
        directory: None,
        start: crate::protocol::WorktreeStart::Branch {
            branch: Some("fix-login".into()),
            base: None,
        },
        path: None,
        git_profile: None,
        issue: None,
        claim: Default::default(),
        options: Default::default(),
        env: None,
    });
    assert_eq!(kind(&added), Some(InfluenceKind::Conversion));
}

#[test]
fn a_message_names_the_space_a_process_without_a_token_acts_as() {
    let mut sent = message(AlertTarget::Space { space: reviewer() });
    if let Operation::Alert(AlertMethod::SendAlert { from, .. }) = &mut sent {
        *from = Some("3".parse().unwrap());
    }
    let from = sent
        .influence()
        .and_then(|influenced| influenced.from.cloned());
    assert_eq!(from, Some("3".parse().unwrap()));
}

#[test]
fn a_post_influences_each_recipient_but_the_reviewer_of_its_finding() {
    let recipients: Vec<SpaceId> = ["w1", "w2", "w3"].map(SpaceId::from).into();
    let influenced = |reviewer: Option<&str>| -> Vec<String> {
        let reviewer = reviewer.map(SpaceId::from);
        (influenced(&recipients, reviewer.as_ref()).into_iter())
            .map(ToString::to_string)
            .collect()
    };
    assert_eq!(influenced(None), ["w1", "w2", "w3"]);
    // A reviewer invited into the finding hears its discussion as any
    // message, whoever holds the finding's opener role now.
    assert_eq!(influenced(Some("w2")), ["w1", "w3"]);
}

#[test]
fn a_finding_exempts_the_reviewer_its_review_names_or_else_its_opener() {
    let (reviewer, opener) = (SpaceId::from("w1"), SpaceId::from("w2"));
    let exempt = |read| exempt(read, Some(&opener));
    assert_eq!(exempt(Some(Some(reviewer.clone()))), Some(reviewer));
    // A review the user wrote has no reviewer to exempt, whoever opens its
    // finding now.
    assert_eq!(exempt(Some(None)), None);
    assert_eq!(exempt(None), Some(opener.clone()));
}
