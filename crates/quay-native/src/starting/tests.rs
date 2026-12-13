use std::ops::ControlFlow;

use shoal_protocol::{
    hub::placement::Decision,
    launches::settling::{Dialogue, ModeOption, OpenChoice, Settled, Settling},
    placement::{Policy, Reason, snapshot::Lifetime},
};

use super::{answered, offered_modes};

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

fn ended(round: Settling) -> Option<Option<String>> {
    match answered(round, &mut Dialogue::default()) {
        ControlFlow::Break(agent) => Some(agent.map(|agent| agent.name().to_owned())),
        ControlFlow::Continue(()) => None,
    }
}

#[test]
fn only_a_settled_round_names_the_default_agent() {
    assert_eq!(
        ended(settled(Some("codex"))),
        Some(Some("codex".to_owned()))
    );
    assert_eq!(ended(settled(None)), Some(None));
    assert_eq!(ended(Settling::Open(OpenChoice::Source)), Some(None));
}

#[test]
fn a_round_the_hub_places_goes_on_with_the_machine_it_chose() {
    let decision = Box::new(Decision {
        machine: "desk".into(),
        name: "desk".into(),
        reason: Reason::Caller {
            lifetime: Lifetime::Lasting,
        },
        policy: Policy::Balanced,
        unanswered: None,
        skipped: Vec::new(),
        agent: None,
    });
    let mut dialogue = Dialogue::default();
    let placed = Settling::Placed {
        decision: decision.clone(),
    };
    assert_eq!(answered(placed, &mut dialogue), ControlFlow::Continue(()));
    assert_eq!(dialogue.placed, Some(decision));

    let dropped = Settling::DroppedOut {
        machine: "desk".into(),
    };
    assert_eq!(answered(dropped, &mut dialogue), ControlFlow::Continue(()));
    assert_eq!(
        (dialogue.placed, dialogue.skipped),
        (None, vec!["desk".into()])
    );
}
