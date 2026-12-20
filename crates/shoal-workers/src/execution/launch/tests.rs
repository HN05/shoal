use std::path::PathBuf;

use super::*;

fn scoped(scoped: bool) -> Environment {
    let token = scoped.then_some((env::SCOPE_TOKEN, "token"));
    token.into_iter().collect()
}

#[test]
fn a_job_and_a_scoped_process_s_command_push_through_their_space_s_gate() {
    let job = Mode::Detached {
        log: PathBuf::from("log"),
        job: true,
        jobserver: None,
        restores: Vec::new(),
        acp: None,
    };
    // A job's wrapper acts for its workspace whoever started it.
    assert!(gates_own_pushes(&job, &scoped(false)));
    // A `shoal run` of an agent or a job step keeps its space's gate.
    let command = Mode::Command;
    assert!(gates_own_pushes(&command, &scoped(true)));
    // The user's own command pushes as the user.
    assert!(!gates_own_pushes(&command, &scoped(false)));
    // So does a `shoal setup` a job step runs.
    assert!(gates_own_pushes(
        &Mode::Setup { worktree: None },
        &scoped(true)
    ));
    // Shoal authorized a publish's pushes itself.
    assert!(!gates_own_pushes(&Mode::Publish, &scoped(true)));
}

#[test]
fn a_demo_pushes_through_its_space_s_gate_whoever_started_it() {
    let launch = shoal_protocol::demos::Launch {
        id: "launch".into(),
        name: "app".into(),
        preset: None,
        open: None,
        scheme: None,
        viewer_command: None,
        environment: Default::default(),
        origin: shoal_protocol::sessions::Origin::created(
            shoal_protocol::sessions::HostName::Zmx,
            "demo".into(),
        ),
    };
    let demo = Mode::Demo {
        launch: Box::new(launch),
    };
    // The daemon starts a demo's wrapper, which carries no starter's token.
    assert!(gates_own_pushes(&demo, &scoped(false)));
}

#[test]
fn only_a_command_that_exits_with_status_0_succeeds() {
    let took = std::time::Duration::from_secs(1);
    let succeeded = |outcome| ran(&outcome, Measured::default(), took).succeeded();
    assert!(succeeded(Outcome::Exited(0)));
    assert!(!succeeded(Outcome::Exited(1)));
    assert!(!succeeded(Outcome::Interrupted(0)));
}
