use shoal_ids::member_ids::MemberId;
use shoal_protocol::{
    hub::rollouts::{MachineStage, Rollout, Stage, StageEnd},
    time::UnixTime,
};

use super::*;

fn machine(name: &str, hub: bool, stage: Stage) -> MachineStage {
    MachineStage {
        member: MemberId::from(name.to_owned()),
        name: name.into(),
        hub,
        stage,
    }
}

fn rollout(end: Option<StageEnd>) -> Rollout {
    Rollout {
        target: "1.4.0".into(),
        schema: Some(10),
        started_at: UnixTime::from_seconds(1),
        machines: vec![
            machine("rex", true, Stage::Staged),
            machine("laptop", false, Stage::Upgrade),
        ],
        end,
    }
}

#[test]
fn each_machine_shows_its_stage() {
    let lines = machine_lines(&rollout(None));

    assert!(lines[0].contains("rex (hub)"), "{lines:?}");
    assert!(lines[0].ends_with("staged"), "{lines:?}");
    assert!(
        lines[1].ends_with(&format!("waits for {HOMEBREW_UPGRADE}")),
        "{lines:?}"
    );
}

#[test]
fn a_cancelled_rollout_names_the_machine_that_stopped_it() {
    let end = StageEnd::Cancelled {
        member: MemberId::from("laptop".to_owned()),
        name: "laptop".into(),
        stage: Stage::CantRead { state: 11 },
    };

    let line = rollout_line(&rollout(Some(end)), "1.3.0");

    assert!(
        line.ends_with("laptop can't read its state at version 11"),
        "{line}"
    );
}

#[test]
fn a_switched_rollout_waits_for_the_machines_that_have_yet_to_run_it() {
    let end = StageEnd::Switched {
        at: UnixTime::from_seconds(2),
    };
    let mut switched = rollout(Some(end));
    switched.machines[0].stage = Stage::Runs;

    let line = rollout_line(&switched, "1.4.0");
    let lines = machine_lines(&switched);

    assert!(line.starts_with("Switched to Shoal 1.4.0"), "{line}");
    assert!(lines[0].ends_with("runs it"), "{lines:?}");
}
