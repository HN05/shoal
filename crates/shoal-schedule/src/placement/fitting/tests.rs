use shoal_protocol::repository::OriginKey;
use shoal_protocol::{
    config::modes::{BuildOutputs, ModeName},
    placement::{
        SkippedBy,
        snapshot::{
            AgentStart, Capacity, Fit, Launches, Lifetime, Machine, Mode, Registered, Request,
            Weight,
        },
    },
};

use super::Fits;

const ORIGIN: &str = "example.com/owner/repo";

fn mode(name: &str, worktree: bool, weight: Weight, label: Option<&str>) -> Mode {
    Mode {
        name: name.into(),
        worktree,
        branch: true,
        repository: true,
        label: label.map(Into::into),
        weight,
        without_outputs: false,
    }
}

fn worker() -> Mode {
    mode(ModeName::DEFAULT.as_str(), true, Weight::Heavy, None)
}

/// A machine that has the repository, whose settings there launch claude
/// by default in `modes`, and outside it launch claude in the worker alone.
fn machine(id: &str, modes: Vec<Mode>) -> Machine {
    let launches = |modes| Launches {
        agents: vec!["claude".into()],
        default_agent: Some("claude".into()),
        modes,
    };
    Machine {
        id: id.into(),
        name: id.into(),
        always_on: true,
        capacity: Some(Capacity {
            repositories: vec![Registered {
                origin: OriginKey::of(ORIGIN),
                launches: launches(modes),
                ..Registered::default()
            }],
            launches: launches(vec![worker()]),
            ..Capacity::default()
        }),
        speed: None,
        exclusive: Default::default(),
    }
}

fn request(start: AgentStart) -> Request {
    Request {
        origin: Some(OriginKey::of(ORIGIN)),
        base: None,
        agent: Some(start),
        lifetime: Lifetime::Lasting,
        caller: "laptop".into(),
        parent: None,
        skipped: Vec::new(),
        origin_elsewhere: false,
        caller_only: Vec::new(),
        holding: Vec::new(),
    }
}

fn labelled(labels: &[&str]) -> AgentStart {
    AgentStart {
        labels: labels.iter().map(|label| (*label).into()).collect(),
        ..AgentStart::default()
    }
}

#[test]
fn a_named_mode_weighs_the_start_by_each_machines_definition() {
    let start = request(AgentStart {
        mode: Some("review".into()),
        ..AgentStart::default()
    });
    let light = machine("light", vec![mode("review", false, Weight::Light, None)]);
    let heavy = machine("heavy", vec![mode("review", false, Weight::Heavy, None)]);
    let without = machine("without", vec![worker()]);
    assert_eq!(start.weight_on(&light), Ok(Weight::Light));
    assert_eq!(start.weight_on(&heavy), Ok(Weight::Heavy));
    assert_eq!(start.weight_on(&without), Err(SkippedBy::NoMode));
}

#[test]
fn labels_select_the_mode_each_machine_labels() {
    let start = request(labelled(&["needs-plan", "area/cli"]));
    let plan = mode("plan", false, Weight::Light, Some("needs-plan"));
    let planning = machine("planning", vec![worker(), plan.clone()]);
    assert_eq!(start.weight_on(&planning), Ok(Weight::Light));
    // Where no label selects a mode, the start takes the default.
    let plain = machine("plain", vec![worker()]);
    assert_eq!(start.weight_on(&plain), Ok(Weight::Heavy));
    // A named mode goes before what the labels select.
    let named = request(AgentStart {
        mode: Some(ModeName::DEFAULT.as_str().into()),
        ..labelled(&["needs-plan"])
    });
    assert_eq!(named.weight_on(&planning), Ok(Weight::Heavy));
    // Without the default, a start that labels select nothing for fits nowhere.
    let bare = machine("bare", vec![plan]);
    assert_eq!(
        request(labelled(&[])).weight_on(&bare),
        Err(SkippedBy::NoMode)
    );
}

#[test]
fn labels_select_only_the_modes_the_start_fits() {
    let start = request(AgentStart {
        fit: Fit {
            worktree: Some(true),
            branch: None,
            repository: Some(true),
        },
        ..labelled(&["needs-plan"])
    });
    let plan = mode("plan", false, Weight::Light, Some("needs-plan"));
    let machine = machine("server", vec![worker(), plan]);
    assert_eq!(start.weight_on(&machine), Ok(Weight::Heavy));
}

#[test]
fn labels_select_no_mode_at_a_commit_for_a_start_on_a_branch() {
    let on_branch = |branch| {
        request(AgentStart {
            fit: Fit {
                worktree: Some(true),
                branch,
                repository: Some(true),
            },
            ..labelled(&["audit"])
        })
    };
    let audit = Mode {
        branch: false,
        ..mode("audit", true, Weight::Light, Some("audit"))
    };
    let machine = machine("server", vec![worker(), audit]);
    assert_eq!(on_branch(Some(true)).weight_on(&machine), Ok(Weight::Heavy));
    assert_eq!(on_branch(None).weight_on(&machine), Ok(Weight::Light));
}

#[test]
fn a_start_whose_labels_select_several_modes_is_heavy() {
    let start = request(labelled(&["needs-plan", "review"]));
    let machine = machine(
        "server",
        vec![
            worker(),
            mode("plan", false, Weight::Light, Some("needs-plan")),
            mode("review", false, Weight::Light, Some("review")),
        ],
    );
    assert_eq!(start.weight_on(&machine), Ok(Weight::Heavy));
}

#[test]
fn a_start_launches_the_agent_it_names_else_each_machines_default() {
    let mut server = machine("server", vec![worker()]);
    assert_eq!(request(labelled(&[])).weight_on(&server), Ok(Weight::Heavy));
    let codex = request(AgentStart {
        agent: Some("codex".into()),
        ..AgentStart::default()
    });
    assert_eq!(codex.weight_on(&server), Err(SkippedBy::NoAgent));
    for capacity in server.capacity.iter_mut() {
        capacity.repositories[0].launches.default_agent = None;
    }
    let unnamed = request(labelled(&[]));
    assert_eq!(unnamed.weight_on(&server), Err(SkippedBy::NoAgent));
}

#[test]
fn a_start_in_a_repository_goes_only_where_the_repository_is() {
    let mut server = machine("server", vec![worker()]);
    for capacity in server.capacity.iter_mut() {
        capacity.repositories.clear();
        let notes = Mode {
            repository: false,
            ..mode("notes", false, Weight::Light, None)
        };
        capacity.launches.modes.push(notes);
    }
    let named = |name: &str, origin: Option<&str>| Request {
        origin: origin.map(OriginKey::of),
        ..request(AgentStart {
            mode: Some(name.into()),
            ..AgentStart::default()
        })
    };
    // Even in a mode without one, since its tracked config may define the
    // mode otherwise there.
    let notes = named("notes", Some(ORIGIN));
    assert_eq!(notes.weight_on(&server), Err(SkippedBy::NoRepository));
    let worker = named(ModeName::DEFAULT.as_str(), Some(ORIGIN));
    assert_eq!(worker.weight_on(&server), Err(SkippedBy::NoRepository));
    // A start without one goes there in a mode without one.
    assert_eq!(named("notes", None).weight_on(&server), Ok(Weight::Light));
}

#[test]
fn the_callers_machine_takes_only_a_repository_it_registers() {
    let mut laptop = machine("laptop", vec![worker()]);
    for capacity in laptop.capacity.iter_mut() {
        capacity.repositories.clear();
    }
    let found_here = request(AgentStart::default());
    assert_eq!(found_here.weight_on(&laptop), Ok(Weight::Heavy));
    let elsewhere = Request {
        origin_elsewhere: true,
        caller_only: Vec::new(),
        ..request(AgentStart::default())
    };
    assert_eq!(elsewhere.weight_on(&laptop), Err(SkippedBy::NoRepository));
}

#[test]
fn a_mode_without_a_repository_goes_by_the_global_config_inside_one() {
    let notes = |weight| Mode {
        repository: false,
        ..mode("notes", false, weight, None)
    };
    // The repository's settings make the mode heavy and launch no codex;
    // the global config, which the start launches under, makes it light.
    let mut server = machine("server", vec![worker(), notes(Weight::Heavy)]);
    for capacity in server.capacity.iter_mut() {
        capacity.launches.modes.push(notes(Weight::Light));
        capacity.launches.agents.push("codex".into());
    }
    let start = request(AgentStart {
        agent: Some("codex".into()),
        mode: Some("notes".into()),
        ..AgentStart::default()
    });
    assert_eq!(start.weight_on(&server), Ok(Weight::Light));
    // A global config without the mode fits it nowhere.
    for capacity in server.capacity.iter_mut() {
        capacity.launches.modes.retain(|mode| mode.name != "notes");
    }
    assert_eq!(start.weight_on(&server), Err(SkippedBy::NoMode));
}

#[test]
fn a_named_mode_fits_only_where_it_starts_the_space_the_start_calls_for() {
    let start = request(AgentStart {
        mode: Some("review".into()),
        fit: Fit {
            worktree: None,
            branch: None,
            repository: Some(true),
        },
        ..AgentStart::default()
    });
    let review = |repository| Mode {
        repository,
        ..mode("review", false, Weight::Light, None)
    };
    let mut elsewhere = machine("elsewhere", vec![worker()]);
    for capacity in elsewhere.capacity.iter_mut() {
        capacity.repositories.clear();
        capacity.launches.modes.push(review(false));
    }
    assert_eq!(start.weight_on(&elsewhere), Err(SkippedBy::NoRepository));
    let inside = machine("inside", vec![worker(), review(true)]);
    assert_eq!(start.weight_on(&inside), Ok(Weight::Light));
    let outside = machine("outside", vec![worker(), review(false)]);
    assert_eq!(start.weight_on(&outside), Err(SkippedBy::NoMode));
}

#[test]
fn the_repositorys_definition_decides_the_space_before_the_global_one_its_weight() {
    let review = |repository, weight| Mode {
        repository,
        ..mode("review", false, weight, None)
    };
    // The repository's review starts without one; the global one in one.
    let mut server = machine("server", vec![worker(), review(false, Weight::Heavy)]);
    for capacity in server.capacity.iter_mut() {
        capacity.launches.modes.push(review(true, Weight::Light));
    }
    let start = |repository| {
        request(AgentStart {
            mode: Some("review".into()),
            fit: Fit {
                worktree: None,
                branch: None,
                repository: Some(repository),
            },
            ..AgentStart::default()
        })
    };
    assert_eq!(start(true).weight_on(&server), Err(SkippedBy::NoMode));
    assert_eq!(start(false).weight_on(&server), Ok(Weight::Light));
}

#[test]
fn a_machine_that_runs_no_heavy_agents_fits_only_light_starts() {
    let modes = vec![worker(), mode("review", false, Weight::Light, None)];
    let mut idle = machine("idle", modes);
    idle.capacity.as_mut().unwrap().max_heavy_agents = Some(0);
    let heavy = request(AgentStart::default());
    let light = request(AgentStart {
        mode: Some("review".into()),
        ..AgentStart::default()
    });
    assert_eq!(heavy.weight_on(&idle), Err(SkippedBy::NoHeavyAgents));
    assert!(!heavy.fits_registered(&idle));
    assert_eq!(light.weight_on(&idle), Ok(Weight::Light));
}

#[test]
fn only_a_mode_that_takes_build_outputs_starts_from_the_seed() {
    let audit = |outputs: BuildOutputs| Mode {
        branch: false,
        without_outputs: !outputs.is_seeded(),
        ..mode("audit", true, Weight::Light, None)
    };
    let notes = Mode {
        without_outputs: true,
        ..mode("notes", false, Weight::Light, None)
    };
    let seeded = |modes: Vec<Mode>, start: AgentStart| {
        let machine = machine("server", modes);
        request(start)
            .fitting_on(&machine)
            .map(|fitting| fitting.seeded)
    };
    let named = |name: &str| AgentStart {
        mode: Some(name.into()),
        ..AgentStart::default()
    };
    assert_eq!(seeded(vec![worker()], named("worker")), Ok(true));
    assert_eq!(
        seeded(vec![audit(BuildOutputs::Seeded)], named("audit")),
        Ok(true)
    );
    assert_eq!(
        seeded(vec![audit(BuildOutputs::Unused)], named("audit")),
        Ok(false)
    );
    assert_eq!(seeded(vec![notes.clone()], named("notes")), Ok(false));
    // Labels that select several modes start from it if any of them does.
    let read_only = Mode {
        label: Some("audit".into()),
        ..audit(BuildOutputs::Unused)
    };
    let both = vec![
        read_only.clone(),
        mode("fix", true, Weight::Heavy, Some("fix")),
    ];
    assert_eq!(seeded(both, labelled(&["audit", "fix"])), Ok(true));
    assert_eq!(seeded(vec![read_only], labelled(&["audit"])), Ok(false));
}
