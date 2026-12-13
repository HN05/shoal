use super::*;
use shoal_protocol::config::permissions::{PermissionChange, PermissionKey};
use shoal_protocol::model::{AgentRestart, AgentResume};
use shoal_protocol::protocol::AgentChange;

fn reviewer() -> SpaceSelector {
    "7".parse().unwrap()
}

fn message(to: AlertTarget) -> Operation {
    Operation::Alert(AlertMethod::SendAlert {
        to,
        from: None,
        message: "Look again at the cache".into(),
        attachments: Vec::new(),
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
    assert_eq!(kind(&message(AlertTarget::All { repository: None })), None);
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
fn a_restart_or_resume_influences_only_by_changing_permissions() {
    let change = Some(PermissionChange {
        dropped: vec![PermissionKey::Push],
        ..PermissionChange::default()
    });
    let restart = |change| {
        Operation::Agent(AgentMethod::RestartAgent {
            space: reviewer(),
            restart: AgentRestart {
                change,
                ..AgentRestart::default()
            },
        })
    };
    assert_eq!(kind(&restart(None)), None);
    assert_eq!(
        kind(&restart(change.clone())),
        Some(InfluenceKind::Permissions)
    );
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
    let converted = Operation::Conversion(ConversionMethod::ConvertAgent {
        space: reviewer(),
        mode: None,
        agent: AgentChange::default(),
    });
    assert_eq!(kind(&converted), Some(InfluenceKind::Conversion));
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
fn a_post_influences_every_space_that_numbers_its_thread() {
    let thread = serde_json::json!({
        "id": 1, "space_number": 1, "item": 1, "space_id": "w1", "space": "cache",
        "kind": "question", "name": "Which database?", "opener": "space",
        "opener_space": {"id": "w1"}, "holder": {"kind": "space", "id": "w2"},
        "created_at": 0, "posts": [],
        "numbers": [
            {"space_id": "w1", "space_number": 1, "item": 1},
            {"space_id": "w2", "space_number": 2, "item": 1},
            {"space_id": "w3", "space_number": 3, "item": 4},
        ],
    });
    let thread: Thread = serde_json::from_value(thread).unwrap();
    let parties: Vec<String> = parties(&thread).iter().map(ToString::to_string).collect();
    assert_eq!(parties, ["w1", "w2", "w3"]);
}
