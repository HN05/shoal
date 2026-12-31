use shoal_protocol::placement::{
    Reason, SkippedBy,
    snapshot::{
        AgentStart, Capacity, Launches, Lifetime, Machine, Mode, Request, Snapshot, Weight,
    },
};

use super::{Local, Placer};

fn snapshot(agents: &[&str]) -> Snapshot {
    Snapshot {
        request: Request {
            origin: None,
            base: None,
            agent: Some(AgentStart {
                agent: Some("claude".into()),
                mode: Some("chat".into()),
                ..AgentStart::default()
            }),
            lifetime: Lifetime::Lasting,
            caller: "hub".into(),
            parent: None,
            skipped: Vec::new(),
            origin_elsewhere: false,
            caller_only: Vec::new(),
            holding: Vec::new(),
        },
        machines: vec![Machine {
            id: "hub".into(),
            name: "hub".into(),
            always_on: true,
            capacity: Some(Capacity {
                launches: Launches {
                    agents: agents.iter().map(|agent| (*agent).into()).collect(),
                    default_agent: None,
                    modes: vec![Mode {
                        name: "chat".into(),
                        worktree: false,
                        branch: true,
                        repository: false,
                        label: None,
                        weight: Weight::Light,
                        without_outputs: false,
                    }],
                },
                ..Capacity::default()
            }),
            speed: None,
            exclusive: Default::default(),
        }],
    }
}

#[test]
fn local_keeps_a_start_on_its_caller_only_where_the_caller_can_launch_it() {
    let placed = Local.place(&snapshot(&["claude"]));
    assert_eq!(
        placed.chosen().map(|placed| placed.reason),
        Some(Reason::Local)
    );
    let skipped = Local.place(&snapshot(&["codex"]));
    assert_eq!(skipped.chosen(), None);
    assert_eq!(skipped.skipped[0].why, SkippedBy::NoAgent);
}
