use std::time::Duration;

use shoal_ids::member_ids::MemberId;
use shoal_protocol::hub::rollouts::Stage;

use super::*;

mod properties;

fn id(name: &str) -> MemberId {
    MemberId::from(name.to_owned())
}

const START: UnixTime = UnixTime::from_seconds(1_000);

fn ask(target: &str) -> Request<'_> {
    static HUB: std::sync::LazyLock<MemberId> = std::sync::LazyLock::new(|| id("hub"));
    Request {
        target,
        running: "1.0.0",
        hub: &HUB,
        now: START,
    }
}

fn moment<'a>(hub: &'a MemberId, connected: &'a [MemberId], after: Duration) -> Moment<'a> {
    Moment {
        hub,
        connected,
        now: START + after,
    }
}

fn recorded(decision: Decision) -> HubRollout {
    match decision.record {
        Change::Put(rollout) => rollout,
        change => panic!("the decision recorded no rollout: {change:?}"),
    }
}

/// A rollout to 1.1.0 the hub staged at state version 10, which notified
/// `connected`.
fn staged(connected: &[MemberId]) -> HubRollout {
    let rollout = recorded(request(None, ask("1.1.0")));
    let hub = id("hub");
    let own = ("1.1.0", Staging::Staged { schema: 10 });
    recorded(own_staged(
        Some(&rollout),
        own,
        9,
        moment(&hub, connected, Duration::ZERO),
    ))
}

#[test]
fn a_request_stages_the_release_on_the_hub_first() {
    let decision = request(None, ask("1.1.0"));

    let rollout = recorded(decision.clone());
    assert_eq!(rollout.target, "1.1.0");
    assert_eq!(rollout.machines.get(&id("hub")), Some(&Stage::Staging));
    assert_eq!(
        decision.steps,
        vec![Step::StageOwn {
            version: "1.1.0".into()
        }]
    );
}

#[test]
fn a_request_for_the_running_release_rolls_nothing_out() {
    assert_eq!(request(None, ask("1.0.0")), Decision::keep());
}

#[test]
fn the_hub_notifies_the_connected_machines_once_it_staged() {
    let (hub, laptop) = (id("hub"), id("laptop"));
    let rollout = recorded(request(None, ask("1.1.0")));

    let decision = own_staged(
        Some(&rollout),
        ("1.1.0", Staging::Staged { schema: 10 }),
        9,
        moment(&hub, std::slice::from_ref(&laptop), Duration::ZERO),
    );

    assert_eq!(
        decision.steps,
        vec![Step::Notify {
            members: vec![laptop.clone()]
        }]
    );
    let rollout = recorded(decision);
    assert_eq!(rollout.schema, Some(10));
    assert_eq!(rollout.machines.get(&laptop), Some(&Stage::Staging));
    assert_eq!(rollout.end, None);
}

#[test]
fn a_hub_without_machines_switches_once_it_staged() {
    let rollout = staged(&[]);

    assert_eq!(rollout.end, Some(End::Switch));
}

#[test]
fn a_release_too_old_for_the_hubs_state_cancels_the_rollout() {
    let hub = id("hub");
    let rollout = recorded(request(None, ask("1.1.0")));

    let decision = own_staged(
        Some(&rollout),
        ("1.1.0", Staging::Staged { schema: 8 }),
        9,
        moment(&hub, &[], Duration::ZERO),
    );

    let stage = Stage::CantRead { state: 9 };
    let told = Step::TellCancelled {
        version: "1.1.0".into(),
        member: hub.clone(),
        stage: stage.clone(),
    };
    assert!(decision.steps.contains(&told), "{:?}", decision.steps);
    assert_eq!(
        recorded(decision).end,
        Some(End::Cancelled { member: hub, stage })
    );
}

#[test]
fn the_stage_ends_once_every_connected_machine_reported() {
    let (hub, laptop, desk) = (id("hub"), id("laptop"), id("desk"));
    let connected = [laptop.clone(), desk.clone()];
    let rollout = staged(&connected);
    let at = moment(&hub, &connected, Duration::from_secs(60));

    let rollout = recorded(reported(
        Some(&rollout),
        (&laptop, "1.1.0", Stage::Staged),
        at,
    ));
    assert_eq!(rollout.end, None);
    let why = "[machine] auto_update is off here".to_owned();
    let decision = reported(
        Some(&rollout),
        (&desk, "1.1.0", Stage::WontFollow { why }),
        at,
    );

    assert_eq!(decision.steps, vec![Step::Switch]);
    assert_eq!(recorded(decision).end, Some(End::Switch));
}

#[test]
fn a_homebrew_machine_holds_the_stage_until_it_upgraded() {
    let (hub, laptop) = (id("hub"), id("laptop"));
    let connected = [laptop.clone()];
    let rollout = staged(&connected);
    let at = moment(&hub, &connected, Duration::from_secs(60));

    let rollout = recorded(reported(
        Some(&rollout),
        (&laptop, "1.1.0", Stage::Upgrade),
        at,
    ));

    assert_eq!(rollout.end, None);
    let late = moment(&hub, &connected, STAGE_LIMIT);
    assert_eq!(recorded(tick(Some(&rollout), late)).end, Some(End::Switch));
}

#[test]
fn a_machine_that_cannot_read_the_release_cancels_it_naming_itself() {
    let (hub, laptop, desk) = (id("hub"), id("laptop"), id("desk"));
    let connected = [laptop.clone(), desk.clone()];
    let rollout = staged(&connected);
    let stage = Stage::CantRead { state: 11 };

    let decision = reported(
        Some(&rollout),
        (&laptop, "1.1.0", stage.clone()),
        moment(&hub, &connected, Duration::from_secs(60)),
    );

    assert_eq!(
        decision.steps,
        vec![
            Step::Cancel {
                members: vec![desk, laptop.clone()],
                version: "1.1.0".into(),
            },
            Step::TellCancelled {
                version: "1.1.0".into(),
                member: laptop.clone(),
                stage: stage.clone(),
            },
        ]
    );
    let rollout = recorded(decision);
    assert_eq!(
        rollout.end,
        Some(End::Cancelled {
            member: laptop,
            stage,
        })
    );
    let late = moment(&hub, &connected, STAGE_LIMIT);
    assert_eq!(tick(Some(&rollout), late), Decision::keep());
}

#[test]
fn a_newer_request_replaces_the_target_and_stages_again() {
    let rollout = staged(&[id("laptop")]);

    let decision = request(Some(&rollout), ask("1.2.0"));

    assert_eq!(
        decision.steps,
        vec![
            Step::Cancel {
                members: vec![id("laptop")],
                version: "1.1.0".into(),
            },
            Step::StageOwn {
                version: "1.2.0".into()
            },
        ]
    );
    let replaced = recorded(decision);
    assert_eq!(replaced.target, "1.2.0");
    assert_eq!(replaced.schema, None);
}

#[test]
fn a_request_for_the_running_release_ends_the_stage() {
    let rollout = staged(&[id("laptop")]);

    let decision = request(Some(&rollout), ask("1.0.0"));

    assert_eq!(decision.record, Change::Delete);
    assert_eq!(
        decision.steps,
        vec![Step::Cancel {
            members: vec![id("laptop")],
            version: "1.1.0".into()
        }]
    );
}

#[test]
fn a_machine_that_connects_during_the_stage_hears_of_it() {
    let desk = id("desk");
    let rollout = staged(&[id("laptop")]);

    let decision = connected(Some(&rollout), &desk, "1.0.0");

    assert_eq!(
        decision.steps,
        vec![Step::Notify {
            members: vec![desk.clone()]
        }]
    );
    assert_eq!(
        recorded(decision).machines.get(&desk),
        Some(&Stage::Staging)
    );
}

#[test]
fn a_machine_that_connects_before_the_hub_staged_waits_for_the_notice() {
    let rollout = recorded(request(None, ask("1.1.0")));

    assert_eq!(
        connected(Some(&rollout), &id("desk"), "1.0.0"),
        Decision::keep()
    );
}

#[test]
fn a_restarted_hub_forgets_the_rollout_of_the_release_it_runs() {
    let rollout = recorded(request(None, ask("1.1.0")));

    assert_eq!(
        resumed(Some(&rollout), "1.1.0", START).record,
        Change::Delete
    );
}

#[test]
fn a_restarted_hub_stages_again_or_switches_again() {
    let staging = recorded(request(None, ask("1.1.0")));
    let switching = staged(&[]);

    assert_eq!(
        resumed(Some(&staging), "1.0.0", START).steps,
        vec![Step::StageOwn {
            version: "1.1.0".into()
        }]
    );
    assert_eq!(
        resumed(Some(&switching), "1.0.0", START).steps,
        vec![Step::Switch]
    );
    assert_eq!(resumed(None, "1.0.0", START), Decision::keep());
}

#[test]
fn a_failed_switch_ends_the_rollout_so_a_request_stages_again() {
    let switching = staged(&[]);

    let decision = switch_failed(Some(&switching), "1.1.0", "no staged copy".into());

    let stage = Stage::Failed {
        error: "no staged copy".into(),
    };
    assert!(
        decision.steps.contains(&Step::TellCancelled {
            version: "1.1.0".into(),
            member: id("hub"),
            stage: stage.clone(),
        }),
        "{:?}",
        decision.steps
    );
    let failed = recorded(decision);
    assert_eq!(
        failed.end,
        Some(End::Cancelled {
            member: id("hub"),
            stage
        })
    );
    let again = request(Some(&failed), ask("1.1.0"));
    assert_eq!(
        again.steps,
        vec![Step::StageOwn {
            version: "1.1.0".into()
        }]
    );
}

#[test]
fn the_hub_switches_each_connected_machine_that_staged_its_release() {
    let (hub, laptop, desk, server) = (id("hub"), id("laptop"), id("desk"), id("server"));
    let connected = [laptop.clone(), desk.clone()];
    let rollout = staged(&connected);
    let at = moment(&hub, &connected, STAGE_LIMIT);
    let rollout = recorded(reported(
        Some(&rollout),
        (&laptop, "1.1.0", Stage::Staged),
        at,
    ));
    assert_eq!(rollout.end, Some(End::Switch));

    // The desk never reported; the server connected after the stage.
    let now = [laptop.clone(), desk, server];
    assert_eq!(switching(Some(&rollout), "1.1.0", &now), vec![laptop]);
    assert_eq!(
        switching(Some(&rollout), "1.2.0", &now),
        Vec::<MemberId>::new()
    );
}

#[test]
fn a_stage_under_way_switches_no_machine() {
    let laptop = id("laptop");
    let rollout = staged(std::slice::from_ref(&laptop));

    assert_eq!(
        switching(Some(&rollout), "1.1.0", &[laptop]),
        Vec::<MemberId>::new()
    );
}

/// The rollout to 1.1.0 that ended its stage in a switch, with the laptop
/// staged, the desk failed and the server not following.
fn switching_rollout() -> HubRollout {
    let (hub, laptop, desk, server) = (id("hub"), id("laptop"), id("desk"), id("server"));
    let connected = [laptop.clone(), desk.clone(), server.clone()];
    let rollout = staged(&connected);
    let at = moment(&hub, &connected, Duration::ZERO);
    let error = "download failed".to_owned();
    let why = "[machine] auto_update is off here".to_owned();
    let reports = [
        (laptop, Stage::Staged),
        (desk, Stage::Failed { error }),
        (server, Stage::WontFollow { why }),
    ];
    let rollout = (reports.into_iter()).fold(rollout, |rollout, (member, stage)| {
        recorded(reported(Some(&rollout), (&member, "1.1.0", stage), at))
    });
    assert_eq!(rollout.end, Some(End::Switch));
    rollout
}

#[test]
fn the_hub_that_runs_the_release_it_switched_to_waits_for_its_machines() {
    let rollout = recorded(resumed(Some(&switching_rollout()), "1.1.0", START));

    assert_eq!(rollout.end, Some(End::Switched { at: START }));
    assert_eq!(rollout.machines.get(&id("hub")), Some(&Stage::Runs));
    let restarted = recorded(resumed(Some(&rollout), "1.1.0", START + STAGE_LIMIT));
    assert_eq!(restarted.end, Some(End::Switched { at: START }));
}

#[test]
fn the_record_ends_once_every_machine_that_follows_runs_the_release() {
    let rollout = recorded(resumed(Some(&switching_rollout()), "1.1.0", START));

    let rollout = recorded(connected(Some(&rollout), &id("laptop"), "1.1.0"));
    assert_eq!(rollout.machines.get(&id("laptop")), Some(&Stage::Runs));
    // A machine the rollout does not count changes nothing.
    let other = connected(Some(&rollout), &id("phone"), "1.1.0");
    assert_eq!(other, Decision::keep());

    let decision = connected(Some(&rollout), &id("desk"), "1.1.0");
    assert_eq!(decision.record, Change::Delete);
}

#[test]
fn a_machine_back_before_the_hub_took_its_rollout_up_counts() {
    let rollout = recorded(connected(
        Some(&switching_rollout()),
        &id("laptop"),
        "1.1.0",
    ));
    assert_eq!(rollout.machines.get(&id("laptop")), Some(&Stage::Runs));
    assert_eq!(rollout.end, Some(End::Switch));
    let still_old = connected(Some(&switching_rollout()), &id("laptop"), "1.0.0");
    assert_eq!(still_old, Decision::keep());
}

#[test]
fn the_record_ends_once_the_hub_ran_the_release_for_its_limit() {
    let rollout = recorded(resumed(Some(&switching_rollout()), "1.1.0", START));
    let hub = id("hub");

    let before = moment(&hub, &[], SWITCH_LIMIT - Duration::from_secs(1));
    assert_eq!(tick(Some(&rollout), before), Decision::keep());
    let after = moment(&hub, &[], SWITCH_LIMIT);
    assert_eq!(tick(Some(&rollout), after).record, Change::Delete);
}

#[test]
fn a_request_after_the_switch_notifies_no_machine_to_let_go() {
    let rollout = recorded(resumed(Some(&switching_rollout()), "1.1.0", START));

    let decision = request(Some(&rollout), ask("1.2.0"));

    assert_eq!(
        decision.steps,
        vec![Step::StageOwn {
            version: "1.2.0".into()
        }]
    );
}

#[test]
fn no_machine_reports_that_it_runs_the_release() {
    let (hub, laptop) = (id("hub"), id("laptop"));
    let rollout = staged(std::slice::from_ref(&laptop));
    let at = moment(&hub, std::slice::from_ref(&laptop), Duration::ZERO);

    let decision = reported(Some(&rollout), (&laptop, "1.1.0", Stage::Runs), at);

    assert_eq!(decision, Decision::keep());
}
