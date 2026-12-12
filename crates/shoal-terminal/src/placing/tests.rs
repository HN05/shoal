use super::*;

const FOCUSED: &str = "terminal.focus = true\n";
const UNFOCUSED: &str = "terminal.focus = false\n";

fn settings(global: &str) -> Effective {
    crate::config::Config::from_toml(global)
        .unwrap()
        .resolve(&Default::default())
        .unwrap()
}

fn told(mode: ModeName, task: &[&str]) -> Launch {
    Launch {
        mode: Some(mode),
        task: task.iter().map(|&arg| arg.into()).collect(),
        ..Launch::default()
    }
}

fn here(global: &str, launch: &Launch, attended: bool, focus: bool) -> Placing {
    let terminal = Terminal {
        here: true,
        attended,
        focus,
        ..Terminal::default()
    };
    placed(global, launch, &terminal, true)
}

fn placed(global: &str, launch: &Launch, terminal: &Terminal, user: bool) -> Placing {
    let mode = launch.mode.clone().unwrap_or(ModeName::DEFAULT);
    let agent = Agent::from("claude");
    let start = Start {
        launch,
        mode: &mode,
        agent: Some(&agent),
        issue_linked: false,
    };
    let calling = Calling {
        terminal,
        starts_in_its_terminal: user,
        background_refused: None,
    };
    placing(&settings(global), calling, start).unwrap()
}

#[test]
fn an_agent_waiting_for_input_skips_the_queue_unless_sent_to_the_background() {
    let waiting = told(ModeName::DEFAULT, &[]);
    assert!(here("", &waiting, true, false).now);
    assert!(here(FOCUSED, &waiting, true, false).now);
    assert!(!here(UNFOCUSED, &waiting, true, false).now);
}

#[test]
fn an_agent_started_without_a_terminal_queues_unless_focused() {
    assert!(!here("", &told(ModeName::DEFAULT, &[]), false, false).now);
    let told = told(ModeName::DEFAULT, &["fix it"]);
    assert!(!here(FOCUSED, &told, false, false).now);
    assert!(here(UNFOCUSED, &told, false, true).now);
}

#[test]
fn the_focus_setting_starts_an_agent_on_an_issue_at_once() {
    let issue = Launch {
        target: Some(StartTarget::Number("4315".into())),
        ..told(ModeName::DEFAULT, &[])
    };
    assert!(here(FOCUSED, &issue, true, false).now);
    assert!(!here("", &issue, true, false).now);
    let plan = Launch {
        mode: Some(ModeName::PLAN),
        ..issue
    };
    assert!(here("", &plan, true, false).now);
}

#[test]
fn an_agent_waiting_for_work_queues() {
    let blocked = Launch {
        blockers: vec!["other".into()],
        ..told(ModeName::DEFAULT, &[])
    };
    assert!(!here("", &blocked, true, false).now);
    assert!(!here(FOCUSED, &blocked, true, false).now);
}

#[test]
fn a_workspaces_linked_issue_prompts_its_worker_as_a_named_one_does() {
    let launch = told(ModeName::DEFAULT, &[]);
    let mode = ModeName::DEFAULT;
    let start = |issue_linked| Start {
        launch: &launch,
        mode: &mode,
        agent: None,
        issue_linked,
    };
    assert!(waits(start(false)));
    assert!(!waits(start(true)));
}

#[test]
fn a_start_here_stays_on_this_machine() {
    let launch = told(ModeName::DEFAULT, &["fix it"]);
    let placed_here = here("", &launch, true, false);
    assert_eq!(placed_here.attach, Some(Attach::Here));
    assert!(placed_here.needs_this_machine && placed_here.here);
    let terminal = Terminal {
        attended: true,
        ..Terminal::default()
    };
    let in_place = placed("", &launch, &terminal, true);
    assert_eq!(in_place.attach, Some(Attach::Here));
    assert!(!in_place.needs_this_machine);
}

#[test]
fn the_user_waits_for_an_orchestrate_chat_on_no_task_only_when_attended() {
    let chat = told(ModeName::ORCHESTRATE, &[]);
    assert!(here("", &chat, true, false).now);
    assert!(!here("", &chat, false, false).now);
}

#[test]
fn a_scoped_callers_start_queues_and_leaves_it() {
    let launch = told(ModeName::DEFAULT, &[]);
    let terminal = Terminal {
        here: true,
        attended: true,
        ..Terminal::default()
    };
    assert!(!placed("", &launch, &terminal, false).now);
    let left = Terminal {
        here: false,
        ..terminal
    };
    assert_eq!(placed("", &launch, &left, false).attach, None);
}

#[test]
fn a_detached_start_refuses_focus() {
    let launch = told(ModeName::DEFAULT, &[]);
    let terminal = Terminal {
        focus: true,
        ..Terminal::default()
    };
    let mode = ModeName::DEFAULT;
    let agent = Agent::from("claude");
    let start = Start {
        launch: &launch,
        mode: &mode,
        agent: Some(&agent),
        issue_linked: false,
    };
    let calling = Calling {
        terminal: &terminal,
        starts_in_its_terminal: true,
        background_refused: None,
    };
    let refused = placing(&settings(""), calling, start).unwrap_err();
    assert!(refused.to_string().contains("--focus"), "{refused}");
}

#[test]
fn a_start_elsewhere_is_shown_here_when_asked() {
    let launch = Launch {
        machine: Some("desk".into()),
        ..told(ModeName::DEFAULT, &["fix it"])
    };
    let shown = here("", &launch, true, false);
    assert!(shown.elsewhere && shown.now);
    let terminal = Terminal {
        attended: true,
        ..Terminal::default()
    };
    let detached = placed("", &launch, &terminal, true);
    assert!(!detached.elsewhere);
    assert_eq!(detached.attach, None);
}

#[test]
fn a_forwarded_start_is_placed_as_one_elsewhere() {
    let launch = Launch {
        forwarded: Some(shoal_protocol::launches::Carried::default()),
        ..told(ModeName::DEFAULT, &["fix it"])
    };
    let shown = here("", &launch, true, false);
    assert!(shown.elsewhere && shown.now);
}

#[test]
fn a_start_left_to_the_daemon_carries_its_background_refusal() {
    let launch = told(ModeName::DEFAULT, &[]);
    let mode = ModeName::DEFAULT;
    let agent = Agent::from("claude");
    let start = Start {
        launch: &launch,
        mode: &mode,
        agent: Some(&agent),
        issue_linked: false,
    };
    let unplaceable = |terminal: &Terminal| {
        let calling = Calling {
            terminal,
            starts_in_its_terminal: false,
            background_refused: Some("no host"),
        };
        placing(&settings(""), calling, start).unwrap().unplaceable
    };
    assert_eq!(
        unplaceable(&Terminal::default()).as_deref(),
        Some("no host")
    );
    let here = Terminal {
        here: true,
        ..Terminal::default()
    };
    assert_eq!(unplaceable(&here), None);
}
