use super::{StartOptions, attaches, needs_this_machine, starts_now, waited_for, waits};
use crate::config::modes::ModeName;
use shoal_protocol::launches::Launch;

/// A launch whose agent is told `task`, or waits for the user without one.
fn told(task: &[&str]) -> Launch {
    Launch {
        task: task.iter().map(|&arg| arg.into()).collect(),
        ..Launch::default()
    }
}

/// Whether the agent of `launch` skips the queue, started from a call
/// `on_terminal`, on no issue a workspace links.
fn now(launch: &Launch, setting: Option<bool>, options: &StartOptions, on_terminal: bool) -> bool {
    starts_now(
        launch,
        setting,
        options,
        on_terminal && waits(launch, false),
    )
}

#[test]
fn an_agent_waiting_for_input_skips_the_queue_unless_sent_to_the_background() {
    let options = StartOptions::default();
    assert!(now(&told(&[]), None, &options, true));
    assert!(now(&told(&[]), Some(true), &options, true));
    assert!(!now(&told(&[]), Some(false), &options, true));
}

#[test]
fn an_agent_started_without_a_terminal_queues() {
    assert!(!now(&told(&[]), None, &StartOptions::default(), false));
}

#[test]
fn an_agent_running_unattended_queues_unless_focused() {
    let unattended = told(&["fix it"]);
    assert!(!now(&unattended, None, &StartOptions::default(), true));
    // The focus setting cannot switch the limit off.
    assert!(!now(
        &unattended,
        Some(true),
        &StartOptions::default(),
        true
    ));
    let focus = StartOptions {
        focus: true,
        ..Default::default()
    };
    assert!(now(&unattended, Some(false), &focus, true));
}

#[test]
fn an_agent_waiting_for_work_queues() {
    let blocked = Launch {
        blockers: vec!["other".into()],
        ..told(&[])
    };
    assert!(!now(&blocked, None, &StartOptions::default(), true));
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

/// Whether the user waits for a start in `mode`, told `task`, under the
/// built-in settings.
fn waited(mode: ModeName, task: &[&str], attended: bool, options: &StartOptions) -> bool {
    let settings = crate::config::Config::default()
        .resolve(&Default::default())
        .unwrap();
    let launch = Launch {
        mode: Some(mode),
        ..told(task)
    };
    waited_for(attended, (&launch, false), &settings, options)
}

#[test]
fn the_user_waits_for_an_orchestrate_chat_on_no_task_only_when_attended() {
    let options = StartOptions::default();
    assert!(waited(ModeName::ORCHESTRATE, &[], true, &options));
    assert!(!waited(ModeName::ORCHESTRATE, &[], false, &options));
}

#[test]
fn a_task_leaves_a_start_in_the_background_unless_focused() {
    let options = StartOptions::default();
    assert!(!waited(ModeName::ORCHESTRATE, &["sort it"], true, &options));
    let focus = StartOptions {
        focus: true,
        ..Default::default()
    };
    assert!(waited(ModeName::ORCHESTRATE, &["sort it"], false, &focus));
}
