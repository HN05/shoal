use super::*;
use shoal_protocol::space_state::SpaceState;

fn chat_in_checkout() -> (crate::model::Space, crate::model::Repository) {
    let repository = crate::model::Repository {
        id: "repo".into(),
        number: 1.into(),
        path: "/repos/shoal".into(),
        source: "/repos/shoal".into(),
        last_used: 0,
        name: Some("shoal".into()),
        workspaces_dir: "/tmp/shoal/repo".into(),
        contribution: false,
        shared_url: None,
        origin: None,
    };
    let chat = crate::model::Space {
        narrowing: Default::default(),
        mode: Some(modes::ModeName::CHAT),
        number: 1.into(),
        id: "chat-id".into(),
        repository: Some(crate::model::SpaceRepository::without_worktree(
            "repo".into(),
        )),
        name: "talk".into(),
        links: Default::default(),
        review: Vec::new(),
        agent_state: None,
        progress: None,
        sleep: None,
        wake_at: None,
        asleep: None,
        restart: None,
        parent: None,
        children: Vec::new(),
        accesses: Vec::new(),
        workdir: crate::model::Workdir::Checkout {
            path: "/repos/shoal".into(),
        },
        agent: Some("claude".into()),
        started_at: crate::time::UnixTime::from_seconds(0),
        tmp_dir: None,
        completion: None,
        labels: Default::default(),
        coordinator_state: None,
        disposable: false,
        hidden: false,
        space_state: SpaceState::of(&shoal_protocol::test_support::states::chat(true)),
        usage: None,
        job: None,
        instead: Default::default(),
    };
    (chat, repository)
}

#[test]
fn codex_keeps_a_standalone_task_as_an_argument() {
    let settings = crate::config::Config::default()
        .resolve(&Default::default())
        .unwrap();
    let mut opening = Opening::New {
        mode: modes::ModeName::DEFAULT,
        subject: None,
        note: None,
    };
    let mut args = vec!["Check the queue".into()];
    opening.include_task(agent_integration(&settings, &"codex".into()), &mut args);
    assert_eq!(args, ["Check the queue"]);
}

#[test]
fn an_explicit_prompt_leaves_codex_positional_arguments_unchanged() {
    let settings = crate::config::Config::default()
        .resolve(&Default::default())
        .unwrap();
    let mut opening = Opening::New {
        mode: modes::ModeName::DEFAULT,
        subject: Subject::for_start(
            Some(Subject::told("Issue 42".into())),
            Some("Check the queue".into()),
        ),
        note: None,
    };
    let mut args = vec!["resume".into(), "--last".into()];
    opening.include_task(agent_integration(&settings, &"codex".into()), &mut args);
    assert_eq!(args, ["resume", "--last"]);
}

#[test]
fn an_acp_agent_takes_a_standalone_task_as_its_prompt() {
    let settings = crate::config::Config::default()
        .resolve(&Default::default())
        .unwrap();
    let mut opening = Opening::New {
        mode: modes::ModeName::DEFAULT,
        subject: None,
        note: None,
    };
    let mut args = vec!["Fix the failing date test".into(), "--verbose".into()];
    opening.include_task(agent_integration(&settings, &"opencode".into()), &mut args);
    assert_eq!(args, ["--verbose"]);
    let Opening::New { subject, .. } = &opening else {
        unreachable!("include_task keeps the opening's kind");
    };
    let prompt = subject
        .as_ref()
        .and_then(|subject| subject.prompt.as_deref());
    assert_eq!(prompt, Some("Fix the failing date test"));
}

#[test]
fn an_explicit_prompt_leaves_an_acp_agents_arguments_unchanged() {
    let settings = crate::config::Config::default()
        .resolve(&Default::default())
        .unwrap();
    let mut opening = Opening::New {
        mode: modes::ModeName::DEFAULT,
        subject: Subject::for_start(None, Some("Check the queue".into())),
        note: None,
    };
    let mut args = vec!["serve".into()];
    opening.include_task(agent_integration(&settings, &"opencode".into()), &mut args);
    assert_eq!(args, ["serve"]);
}

/// A chat's agent that takes its rules only in its first message gets
/// them there ahead of what it is told, such as what its converted space
/// is now, while one that takes them apart gets what it is told alone.
#[test]
fn a_chats_agent_gets_its_rules_in_its_first_message_unless_it_takes_them_apart() {
    let settings = crate::config::Config::default()
        .resolve(&Default::default())
        .unwrap();
    let (chat, repository) = chat_in_checkout();
    let space = HomeRecords {
        space: chat,
        repository: Some(repository),
    };
    let home = space.home();
    let opening = Opening::New {
        mode: modes::ModeName::CHAT,
        subject: Some(Subject::told("You now work in a workspace.".into())),
        note: None,
    };
    let brief = || {
        opening
            .brief(
                (&settings, TypedPrompts::Unavailable),
                &"claude".into(),
                home,
            )
            .unwrap()
    };

    let joined = delivered(brief(), home, false, false);
    assert_eq!(joined.first_message, None);
    assert!(joined.system.contains("/repos/shoal"), "{}", joined.system);
    assert!(
        joined.system.ends_with("You now work in a workspace."),
        "{}",
        joined.system
    );

    let apart = delivered(brief(), home, true, false);
    let told = apart.first_message.unwrap();
    assert!(told.contains("You now work in a workspace."), "{told}");
    assert!(!told.contains("/repos/shoal"), "{told}");
}

/// A handoff's note follows the mode's instructions, which follow what the
/// new session is told.
#[test]
fn a_new_sessions_note_ends_its_first_message() {
    let settings = crate::config::Config::default()
        .resolve(&Default::default())
        .unwrap();
    let (chat, repository) = chat_in_checkout();
    let space = HomeRecords {
        space: chat,
        repository: Some(repository),
    };
    let home = space.home();
    let opening = Opening::New {
        mode: modes::ModeName::DEFAULT,
        subject: Some(Subject::told("Codex takes over.".into())),
        note: Some("Focus on the failing test".into()),
    };
    let brief = opening
        .brief(
            (&settings, TypedPrompts::Unavailable),
            &"codex".into(),
            home,
        )
        .unwrap();
    let first = brief.first_message.unwrap();
    assert!(first.starts_with("Codex takes over.\n\n"), "{first}");
    assert!(first.ends_with("\n\nFocus on the failing test"), "{first}");
    // The mode's instructions come between them.
    assert_ne!(first, "Codex takes over.\n\nFocus on the failing test");
}

#[test]
fn a_resumed_session_whose_mode_is_gone_gets_the_default_rules() {
    let settings = crate::config::Config::default()
        .resolve(&Default::default())
        .unwrap();
    let (chat, repository) = chat_in_checkout();
    let space = HomeRecords {
        space: chat,
        repository: Some(repository),
    };
    let home = space.home();
    let system = |mode: modes::ModeName| {
        let opening = Opening::Resumed {
            mode,
            message: None,
        };
        let brief = opening.brief(
            (&settings, TypedPrompts::Unavailable),
            &"codex".into(),
            home,
        );
        brief
            .map(|brief| brief.system)
            .map_err(|error| format!("{error:#}"))
    };
    let kept = system(modes::ModeName::DEFAULT);
    assert!(kept.is_ok(), "{kept:?}");
    assert_eq!(system("removed".into()), kept);
}

/// A session that starts anew in place of a lost one begins a session as
/// a first launch does, so its wrapper keeps the command to run again.
#[test]
fn a_session_started_anew_begins_one_though_it_replaces_a_stopped_one() {
    let replacing = LaunchOptions {
        replaces: vec!["record.json".into()],
        ..Default::default()
    };
    let anew = Opening::Anew {
        mode: modes::ModeName::DEFAULT,
        subject: None,
        note: None,
    };
    assert!(anew.begins_session(&replacing));
    let continued = Opening::New {
        mode: modes::ModeName::DEFAULT,
        subject: None,
        note: None,
    };
    assert!(!continued.begins_session(&replacing));
    let forked = LaunchOptions {
        origin: SessionOrigin::Fork("s1".into()),
        ..Default::default()
    };
    assert!(!anew.begins_session(&forked));
}

#[test]
fn a_new_session_opens_with_its_task_and_then_the_waiting_alerts() {
    let task = Some("Fix the login".to_owned());
    let alerts = Some("Shoal started this turn with these updates:".to_owned());
    let opening = with_waiting_alerts(task.clone(), alerts.clone()).unwrap();
    assert!(
        opening.starts_with("Fix the login\n\nShoal started"),
        "{opening}"
    );
    assert_eq!(with_waiting_alerts(None, alerts.clone()), alerts);
    assert_eq!(with_waiting_alerts(task.clone(), None), task);
}

#[test]
fn only_terminal_agents_with_a_prompt_hook_open_with_the_waiting_alerts() {
    let settings = crate::config::Config::default()
        .resolve(&Default::default())
        .unwrap();
    let opens = |name: &str| opens_with_alerts(&settings, &name.into());
    assert!(opens("claude"));
    assert!(opens("codex"));
    // The wrapper prompts an ACP agent with them once it idles.
    assert!(!opens("opencode"));
    assert!(!opens("my-tool"));
}

#[test]
fn a_fresh_session_is_told_only_its_rules_and_its_prompt() {
    let settings = crate::config::Config::default()
        .resolve(&Default::default())
        .unwrap();
    let (chat, repository) = chat_in_checkout();
    let space = HomeRecords {
        space: chat,
        repository: Some(repository),
    };
    let brief = |prompt: Option<&str>| {
        let opening = Opening::Fresh {
            mode: "worker".into(),
            prompt: prompt.map(str::to_owned),
        };
        let typed = (&settings, TypedPrompts::Unavailable);
        let brief = opening.brief(typed, &"claude".into(), space.home());
        (brief.unwrap(), opening.waits_for_work())
    };

    let (prompted, waits) = brief(Some("Check disk usage"));
    assert!(!waits);
    assert_eq!(prompted.first_message.as_deref(), Some("Check disk usage"));
    assert!(
        prompted.system.contains("/repos/shoal"),
        "{}",
        prompted.system
    );
    let (waiting, waits) = brief(None);
    assert!(waits);
    assert_eq!(waiting.first_message, None);
    assert_eq!(waiting.system, prompted.system);
}
