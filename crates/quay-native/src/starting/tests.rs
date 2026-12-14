use std::ops::ControlFlow;

use quay_core::starts::{StartItem, StartOf};
use shoal_protocol::{
    forge::items::reference::ItemInput,
    hub::placement::Decision,
    launches::{
        ItemChoice,
        settling::{Dialogue, ModeOption, OpenChoice, Settled, Settling},
    },
    placement::{Policy, Reason, snapshot::Lifetime},
};

use super::{answered, launch_on, offered_modes};

#[test]
fn a_start_on_an_item_names_it_as_its_kind() {
    let on = |item| {
        let launch = launch_on(&StartOf {
            repository: "r1".into(),
            item,
        });
        (launch.issue, launch.pr)
    };
    let named = |number| Some(ItemChoice::Named(ItemInput::Number(number)));
    assert_eq!(on(Some(StartItem::Issue(42))), (named(42), None));
    assert_eq!(on(Some(StartItem::Pr(7))), (None, named(7)));
    assert_eq!(on(None), (None, None));
}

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
