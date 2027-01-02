use super::*;
use crate::{
    cli::context::Context,
    model::Workspace,
    paths::Paths,
    sessions::{HostName, Origin},
    state::WorkspaceState,
};

fn space(name: &str) -> Target {
    Target::from(crate::model::Space::from(Workspace::new_record(
        "repository".into(),
        name.into(),
        name.into(),
        crate::model::Head::Branch(name.into()),
        WorkspaceState::Ready,
    )))
}

fn elsewhere(name: &str, machine: &str) -> Target {
    let member = serde_json::from_value(serde_json::json!({
        "id": machine, "number": 1, "kind": "machine", "name": machine, "joined_at": 0,
        "connected": true, "hub": false,
    }));
    Target {
        machine: Some(member.unwrap()),
        ..space(name)
    }
}

fn selection(named: bool) -> Selection {
    Selection {
        spaces: Vec::new(),
        skipped: Vec::new(),
        places: HashMap::new(),
        named,
    }
}

fn answer(outcome: RestartOutcome) -> Result<RestartAnswer> {
    Ok(RestartAnswer {
        outcome,
        superseded: None,
    })
}

#[test]
fn a_pending_restart_says_how_it_starts_and_how_to_replace_or_cancel_it() {
    let asked = |fresh, prompt: Option<&str>| AgentRestart {
        fresh,
        prompt: prompt.map(str::to_owned),
        ..AgentRestart::default()
    };
    let turn = |restart| waiting(&RestartWait::Turn, &restart, 7.into());
    let plain = turn(asked(false, None));
    assert_eq!(
        plain,
        "restarts once its turn ends; shoal restart s7 --now replaces this restart and interrupts the turn, shoal restart s7 --cancel cancels it"
    );
    for (restart, starts) in [
        (asked(false, Some("Check")), "restarts with the prompt once"),
        (asked(true, None), "starts a new session once"),
        (
            asked(true, Some("Check")),
            "starts a new session with the prompt once",
        ),
    ] {
        let shown = turn(restart);
        assert!(shown.starts_with(starts), "{shown}");
    }
}

#[test]
fn a_newer_restart_names_the_options_it_replaced() {
    assert_eq!(
        replaced(&AgentRestart::default()),
        "Replaced the pending restart"
    );
    let fresh = AgentRestart {
        fresh: true,
        prompt: Some("Check disk usage".into()),
        ..AgentRestart::default()
    };
    assert_eq!(
        replaced(&fresh),
        "Replaced the pending restart with --fresh --prompt \"Check disk usage\""
    );
}

#[test]
fn every_agent_takes_a_place_among_all_the_command_selected() {
    let ctx = Context::new(
        Paths::for_test(std::path::Path::new("state")),
        Default::default(),
        true,
    )
    .typed_as();
    let asked = AgentRestart::default();
    let mut progress = Progress::new(&ctx, 4, &selection(true), &asked);
    progress.skipped(Skipped {
        space: "gone".into(),
        agent: None,
        machine: None,
        reason: "no agent runs there".into(),
    });
    progress.ended(&space("api"), Err(anyhow::anyhow!("claude disconnected")));
    let waits = RestartOutcome::Waits {
        agent: "claude".into(),
        waits: RestartWait::Turn,
    };
    progress.ended(&elsewhere("web", "desk"), answer(waits));
    assert_eq!(progress.next(), "(4/4)");
    let [pending] = progress.pending.as_slice() else {
        panic!("expected one pending restart");
    };
    assert_eq!(pending.machine.as_deref(), Some("desk"));
    // A restart the daemon took for later is no failure.
    assert_eq!(progress.report.into_parts().1.len(), 1);
}

#[test]
fn a_space_without_an_agent_of_the_filter_is_reported_only_when_named() {
    let ctx = Context::new(
        Paths::for_test(std::path::Path::new("state")),
        Default::default(),
        true,
    )
    .typed_as();
    let absent = || {
        answer(RestartOutcome::Absent {
            agent: Some("claude".into()),
            reason: "no claude agent runs there".into(),
        })
    };
    let asked = AgentRestart::default();
    let mut named = Progress::new(&ctx, 2, &selection(true), &asked);
    named.ended(&space("api"), absent());
    assert_eq!(named.skipped.len(), 1);
    assert_eq!(named.next(), "(2/2)");
    // Without names, the space leaves the count.
    let asked = AgentRestart::default();
    let mut all = Progress::new(&ctx, 2, &selection(false), &asked);
    all.ended(&space("api"), absent());
    assert!(all.skipped.is_empty());
    assert_eq!(all.next(), "(1/1)");
}

#[test]
fn a_restart_names_the_place_its_agent_moved_to() {
    let session = Origin::created(HostName::Zmx, "api".into());
    let moved = restarted(("api", "api"), "(1/2)", &[], Some(&session));
    assert!(moved.contains("in a detached zmx session"), "{moved}");
    // An agent in its earlier place, or outside a terminal host, is
    // reported without one.
    let before = [
        Origin::created(HostName::Zmx, "web".into()),
        session.clone(),
    ];
    let kept = restarted(("api", "api"), "(1/2)", &before, Some(&session));
    assert_eq!(kept, "Restarted api (1/2)");
    assert_eq!(restarted(("api", "api"), "(1/2)", &[], None), kept);
}

#[test]
fn a_failed_restart_names_the_machine_of_its_space() {
    let ctx = Context::new(
        Paths::for_test(std::path::Path::new("state")),
        Default::default(),
        true,
    )
    .typed_as();
    let asked = AgentRestart::default();
    let mut progress = Progress::new(&ctx, 1, &selection(true), &asked);
    let offline = anyhow::anyhow!("machine desk is offline");
    progress.ended(&elsewhere("api", "desk"), Err(offline));
    let mut failed = Vec::new();
    let report = progress.report.finish(&ctx, "", |restarted, failures| {
        failed = failures;
        Restarted {
            restarted,
            pending: Vec::new(),
            failed: Vec::new(),
            skipped: Vec::new(),
            interrupted: false,
        }
    });
    assert_eq!(report.unwrap(), 1);
    let workspaces: Vec<&str> = failed.iter().map(|f| f.workspace.as_str()).collect();
    assert_eq!(workspaces, ["api on desk"]);
}
