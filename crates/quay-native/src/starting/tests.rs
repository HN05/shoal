use shoal_protocol::launches::settling::{ModeOption, OpenChoice, Settled, Settling};

use super::{default_agent, offered_modes};

fn settled(agent: Option<&str>) -> Settling {
    Settling::Settled(Box::new(Settled {
        mode: "worker".into(),
        agent: agent.map(|name| name.parse().unwrap()),
        placing: Default::default(),
        machine: None,
    }))
}

#[test]
fn only_a_round_that_leaves_the_mode_open_offers_modes() {
    let plan = ModeOption {
        name: "plan".into(),
        worktree: false,
        branch: false,
        repository: true,
    };
    let open = Settling::Open(OpenChoice::Mode {
        options: vec![plan.clone()],
    });
    assert_eq!(offered_modes(open), [plan]);
    assert_eq!(offered_modes(settled(None)), []);
    assert_eq!(offered_modes(Settling::Open(OpenChoice::Source)), []);
}

#[test]
fn only_a_settled_round_names_the_default_agent() {
    let named = default_agent(settled(Some("codex")));
    assert_eq!(named.as_ref().map(|agent| agent.name()), Some("codex"));
    assert_eq!(default_agent(settled(None)), None);
    assert_eq!(default_agent(Settling::Open(OpenChoice::Source)), None);
}
