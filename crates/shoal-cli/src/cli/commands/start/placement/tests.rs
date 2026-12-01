use super::{SettledStart, StartOptions, attaches, needs_this_machine, waited_for, waits};
use crate::config::modes::ModeName;
use shoal_protocol::launches::{Launch, StartTarget};

/// A launch whose agent is told `task`, or waits for the user without one.
fn told(task: &[&str]) -> Launch {
    Launch {
        task: task.iter().map(|&arg| arg.into()).collect(),
        ..Launch::default()
    }
}

/// Whether the user waits for a start of `launch`, so that it skips the
/// queue, under the global config `global`, on no issue a workspace links.
fn now(global: &str, launch: &Launch, attended: bool, options: &StartOptions) -> bool {
    let settings = crate::config::Config::from_toml(global)
        .unwrap()
        .resolve(&Default::default())
        .unwrap();
    let mode = (launch.mode.clone()).unwrap_or(ModeName::DEFAULT);
    let settled = SettledStart {
        mode: &mode,
        issue_linked: false,
        agent: None,
    };
    waited_for(attended, (launch, settled), &settings, options)
}

/// A launch in `mode` whose agent is told `task`.
fn in_mode(mode: ModeName, task: &[&str]) -> Launch {
    Launch {
        mode: Some(mode),
        ..told(task)
    }
}

const FOCUSED: &str = "terminal.focus = true\n";
const UNFOCUSED: &str = "terminal.focus = false\n";

#[test]
fn an_agent_waiting_for_input_skips_the_queue_unless_sent_to_the_background() {
    let options = StartOptions::default();
    assert!(now("", &told(&[]), true, &options));
    assert!(now(FOCUSED, &told(&[]), true, &options));
    assert!(!now(UNFOCUSED, &told(&[]), true, &options));
}

#[test]
fn an_agent_started_without_a_terminal_queues() {
    let options = StartOptions::default();
    assert!(!now("", &told(&[]), false, &options));
    assert!(!now(FOCUSED, &told(&["fix it"]), false, &options));
}

#[test]
fn an_agent_running_unattended_queues_unless_focused() {
    let unattended = told(&["fix it"]);
    assert!(!now("", &unattended, true, &StartOptions::default()));
    let focus = StartOptions {
        focus: true,
        ..Default::default()
    };
    assert!(now(UNFOCUSED, &unattended, true, &focus));
}

#[test]
fn the_focus_setting_starts_an_agent_on_an_issue_at_once() {
    let options = StartOptions::default();
    let issue = Launch {
        target: Some(StartTarget::Number("4315".into())),
        ..told(&[])
    };
    assert!(now(FOCUSED, &issue, true, &options));
    // The built-in plan mode focuses its launches.
    assert!(now(
        "",
        &Launch {
            mode: Some(ModeName::PLAN),
            ..issue.clone()
        },
        true,
        &options
    ));
    assert!(!now("", &issue, true, &options));
}

#[test]
fn an_agent_waiting_for_work_queues() {
    let blocked = Launch {
        blockers: vec!["other".into()],
        ..told(&[])
    };
    assert!(!now("", &blocked, true, &StartOptions::default()));
    assert!(!now(FOCUSED, &blocked, true, &StartOptions::default()));
}

#[test]
fn a_workspaces_linked_issue_prompts_its_worker_as_a_named_one_does() {
    assert!(waits(&told(&[]), false));
    assert!(!waits(&told(&[]), true));
}

#[test]
fn a_start_here_stays_on_this_machine_while_one_beside_the_terminal_is_placed() {
    let here = StartOptions {
        here: true,
        ..Default::default()
    };
    assert!(needs_this_machine(&here, true, false));
    assert!(!needs_this_machine(&StartOptions::default(), true, false));
}

#[test]
fn a_start_placed_elsewhere_attaches_only_when_it_skips_that_machines_queue() {
    assert!(!attaches(false, true));
    assert!(attaches(true, true));
    // One that stays here runs in the caller once the queue starts it.
    assert!(attaches(false, false));
}

#[test]
fn the_user_waits_for_an_orchestrate_chat_on_no_task_only_when_attended() {
    let options = StartOptions::default();
    assert!(now(
        "",
        &in_mode(ModeName::ORCHESTRATE, &[]),
        true,
        &options
    ));
    assert!(!now(
        "",
        &in_mode(ModeName::ORCHESTRATE, &[]),
        false,
        &options
    ));
}

#[test]
fn a_focus_flag_waits_for_a_start_even_without_a_terminal() {
    let focus = StartOptions {
        focus: true,
        ..Default::default()
    };
    assert!(now(
        "",
        &in_mode(ModeName::DEFAULT, &["sort it"]),
        false,
        &focus
    ));
}
