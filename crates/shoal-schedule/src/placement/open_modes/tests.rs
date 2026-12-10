use shoal_protocol::{
    config::modes::ModeName,
    placement::{
        Policy,
        snapshot::{
            AgentStart, Capacity, Launches, Lifetime, Machine, Mode, Registered, Request, Snapshot,
            Weight,
        },
    },
};

use super::open_modes;
use crate::placement::{Balanced, Placer};

const ORIGIN: &str = "example.com/owner/repo";

fn mode(name: &str, worktree: bool, weight: Weight, label: Option<&str>) -> Mode {
    Mode {
        name: name.into(),
        worktree,
        branch: true,
        repository: true,
        label: label.map(Into::into),
        weight,
    }
}

fn worker() -> Mode {
    mode(ModeName::DEFAULT.as_str(), true, Weight::Heavy, None)
}

fn plan() -> Mode {
    mode("plan", false, Weight::Light, Some("needs-plan"))
}

/// An `always_on` machine with the repository, whose settings there launch
/// `agent` in `modes`, with `max_heavy_agents` as `capacity` says.
fn machine(id: &str, agent: &str, modes: Vec<Mode>, capacity: Capacity) -> Machine {
    Machine {
        id: id.into(),
        name: id.into(),
        always_on: true,
        capacity: Some(Capacity {
            repositories: vec![Registered {
                origin: ORIGIN.into(),
                launches: Launches {
                    agents: vec![agent.into()],
                    default_agent: Some(agent.into()),
                    modes,
                },
                ..Registered::default()
            }],
            light_free: true,
            ..capacity
        }),
        speed: None,
        exclusive: Default::default(),
    }
}

/// A start of claude in the repository from `fedora`, in `mode` where it
/// names one, of an item that carries `labels`.
fn request(mode: Option<&str>, labels: &[&str]) -> Request {
    Request {
        origin: Some(ORIGIN.into()),
        base: None,
        agent: Some(AgentStart {
            agent: Some("claude".into()),
            mode: mode.map(Into::into),
            labels: labels.iter().map(|label| (*label).into()).collect(),
            ..AgentStart::default()
        }),
        lifetime: Lifetime::Lasting,
        caller: "fedora".into(),
        parent: None,
        skipped: Vec::new(),
        origin_elsewhere: false,
        caller_only: Vec::new(),
    }
}

fn names(modes: Vec<Mode>) -> Vec<String> {
    modes.into_iter().map(|mode| mode.name).collect()
}

/// `fedora` with heavy room, and `shoal`, which runs no heavy agents.
fn machines() -> Vec<Machine> {
    let heavy_room = Capacity {
        heavy_free: 2,
        memory_free: Some(64),
        ..Capacity::default()
    };
    let no_heavy = Capacity {
        max_heavy_agents: Some(0),
        ..Capacity::default()
    };
    vec![
        machine("fedora", "claude", vec![worker(), plan()], heavy_room),
        machine("shoal", "claude", vec![worker(), plan()], no_heavy),
    ]
}

#[test]
fn an_unlabelled_start_may_take_any_mode_a_fitting_machine_reports_once() {
    let mut machines = machines();
    let review = mode(ModeName::REVIEW.as_str(), true, Weight::Heavy, None);
    let chat = mode("chat", false, Weight::Light, None);
    machines.push(machine(
        "desk",
        "claude",
        vec![chat, review.clone()],
        Capacity::default(),
    ));
    // A machine without the agent fits the start in none of its modes.
    let other = mode("other", true, Weight::Heavy, None);
    machines.push(machine("mini", "codex", vec![other], Capacity::default()));
    let snapshot = Snapshot {
        request: request(None, &[]),
        machines,
    };
    assert_eq!(
        names(open_modes(&snapshot, Policy::Balanced)),
        ["worker", "plan", "chat"]
    );
}

#[test]
fn labels_narrow_the_open_modes_to_those_they_select() {
    let snapshot = Snapshot {
        request: request(None, &["needs-plan"]),
        machines: machines(),
    };
    assert_eq!(names(open_modes(&snapshot, Policy::Balanced)), ["plan"]);
}

#[test]
fn under_the_local_policy_only_the_callers_modes_are_open() {
    let mut machines = machines();
    machines[0] = machine("fedora", "claude", vec![worker()], Capacity::default());
    let snapshot = Snapshot {
        request: request(None, &[]),
        machines,
    };
    assert_eq!(names(open_modes(&snapshot, Policy::Local)), ["worker"]);
    assert_eq!(
        names(open_modes(&snapshot, Policy::Balanced)),
        ["worker", "plan"]
    );
}

#[test]
fn a_start_that_names_its_mode_leaves_none_open() {
    let snapshot = Snapshot {
        request: request(Some("plan"), &[]),
        machines: machines(),
    };
    assert_eq!(open_modes(&snapshot, Policy::Balanced), []);
}

#[test]
fn a_start_weighs_as_the_mode_it_runs_in() {
    let place = |request| {
        let snapshot = Snapshot {
            request,
            machines: machines(),
        };
        Balanced
            .place(&snapshot)
            .chosen()
            .map(|placed| placed.machine.to_string())
    };
    // Unnamed and unlabelled, it would run as the default mode, which is
    // heavy, so it skips the machine that runs no heavy agents.
    assert_eq!(place(request(None, &[])).as_deref(), Some("fedora"));
    // Named as the light mode the caller picked, it goes there.
    assert_eq!(place(request(Some("plan"), &[])).as_deref(), Some("shoal"));
    assert_eq!(
        place(request(None, &["needs-plan"])).as_deref(),
        Some("shoal")
    );
}
