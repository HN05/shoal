use crate::client::connection::CommandPaths;
use crate::model::Space;
use crate::test_support::install_hook_script;
use anyhow::Result;
use rustix::{
    io::Errno,
    process::{Pid, Signal},
};
use shoal_core::execution::recovery::LastSessionExt;
use shoal_core::test_support::{
    stalls::{HANG_LIMIT, guard, guard_within},
    steps::Steps,
};
use shoal_daemon::test_daemon::{
    Manager, StopRequest,
    overload::{
        FIXTURE_LOCK, Site, chat_fixture, configure_disk_fixture, configure_fixture,
        execution_agent, fixture, fixture_reporting, record_group, report_session, serve_fixture,
        wait_launched, wait_paused, wait_started,
    },
};
use shoal_ids::{execution_ids::ExecutionId, queue_entry_ids::QueueEntryId};
use shoal_protocol::assignments::Done;
use shoal_protocol::space_names::SpaceSelector;
use shoal_protocol::{alerts::AlertKind, files::Attacher};
use shoal_selectors::Selector;
use std::{fs, future::Future, time::Duration};

mod admitted_commands;
mod agent_restart;
mod idle_cleanup;
mod idle_stop;
mod renumbering;
mod restart;

async fn last_sessions(
    manager: &Manager,
    workspace: &crate::model::Workspace,
) -> Vec<shoal_core::execution::recovery::LastSession> {
    use shoal_core::execution::recovery::SavedValue;
    let saved = manager.agents.saved_entries(&workspace.id).await.unwrap();
    (saved.into_iter())
        .filter_map(|entry| match entry.value {
            SavedValue::LastSession(last) => Some(*last),
            _ => None,
        })
        .collect()
}

fn launch(
    manager: &Manager,
    workspace: &crate::model::Workspace,
) -> tokio::task::JoinHandle<Result<i32>> {
    launch_child(
        manager,
        workspace,
        "execution::tests::overload::tracked_agent_child",
    )
}

fn launch_child(
    manager: &Manager,
    workspace: &crate::model::Workspace,
    test: &str,
) -> tokio::task::JoinHandle<Result<i32>> {
    run_child(child_command(manager, workspace, test))
}

fn child_command(
    manager: &Manager,
    workspace: &crate::model::Workspace,
    test: &str,
) -> tokio::process::Command {
    let mut command = crate::test_support::isolated_test(&manager.paths.home, test);
    command.env("SHOAL_TEST_WORKSPACE", &workspace.id);
    command
}

fn run_child(mut command: tokio::process::Command) -> tokio::task::JoinHandle<Result<i32>> {
    tokio::spawn(async move {
        let status = command.status().await?;
        Ok(shoal_core::execution::exit_code(status))
    })
}

#[tokio::test]
async fn built_in_agents_resume_without_configuration_or_a_session_picker() {
    let root = tempfile::tempdir().unwrap();
    let mut command = crate::test_support::isolated_test(
        root.path(),
        "execution::tests::overload::built_in_restore_child",
    );
    assert!(
        guard_within(2 * HANG_LIMIT, "the command's exit", command.status())
            .await
            .unwrap()
            .success()
    );
}

#[tokio::test]
async fn a_chats_agent_resumes_with_its_chats_rules_hooks_and_directories() {
    let root = tempfile::tempdir().unwrap();
    let mut command = crate::test_support::isolated_test(
        root.path(),
        "execution::tests::overload::chat_restore_child",
    );
    assert!(
        guard_within(2 * HANG_LIMIT, "the command's exit", command.status())
            .await
            .unwrap()
            .success()
    );
}

#[tokio::test]
#[ignore = "isolated recovery lookup launched by the chat restore test"]
async fn chat_restore_child() {
    if std::env::var_os("SHOAL_TEST_HELPER").is_none() {
        return;
    }
    let (_root, manager, workspace, serving) = fixture().await;
    let paths = CommandPaths::new(manager.paths.clone(), None);
    let checkout = manager
        .repositories
        .repository(workspace.repository_id())
        .await
        .unwrap()
        .path;
    fs::write(
        checkout.join(".shoal.toml"),
        "[agents.profiles.claude]\ncommand = ['claude-fixture', '{args}']\n",
    )
    .unwrap();
    let chat = manager
        .start_chat(
            workspace.repository_id().clone().into(),
            "talk".into(),
            "claude".into(),
            None,
        )
        .await
        .unwrap();
    let records = crate::homes::records(&paths, &SpaceSelector::id(&chat.id))
        .await
        .unwrap();
    let home = records.home();
    assert_eq!(home.path(), checkout);

    let session = "s1".into();
    let restored = crate::execution::Restored {
        mode: &crate::model::chat_mode(),
        ..restored("claude", Some(&session))
    };
    let recovery = crate::execution::restore::resolve(
        crate::caller::Caller::of(&paths),
        home,
        restored,
        None,
        Default::default(),
    )
    .await
    .unwrap();

    // It continues its session, told the chat's rules again, with the
    // hooks of a chat and its directories: `/tmp`, the default agent
    // directory, and its repository's workspaces directory, where it works in
    // the children it splits and which holds its temporary directory.
    let settings = crate::settings::of(
        &paths,
        crate::protocol::ConfigTarget::Space(SpaceSelector::id(&chat.id)),
    )
    .await
    .unwrap();
    let rules = crate::agents::restored_instruction_args(
        (&settings, crate::agents::TypedPrompts::Unavailable),
        &"claude".into(),
        home,
        &crate::model::chat_mode(),
    );
    assert!(!rules.is_empty());
    let tool = &crate::ai::tools(&Default::default())["claude"];
    let hooks = crate::agents::hook_args(tool.integration, (&records.space).into(), false).unwrap();
    let workspaces_dir = fs::canonicalize(workspace.path.parent().unwrap()).unwrap();
    let directories = [fs::canonicalize("/tmp").unwrap(), workspaces_dir];
    let expected: Vec<std::ffi::OsString> = ["claude-fixture", "--resume", "s1"]
        .into_iter()
        .map(std::ffi::OsString::from)
        .chain(rules)
        .chain(hooks)
        .chain(
            directories
                .iter()
                .flat_map(|directory| tool.launch.arguments.add_dir_args(directory)),
        )
        .collect();
    let (_prompt, arguments) = recovery.command.split_last().unwrap();
    assert_eq!(arguments, expected);
    serving.abort();
}

#[tokio::test]
async fn a_chat_restored_after_a_move_opens_with_where_it_moved() {
    let root = tempfile::tempdir().unwrap();
    let mut command = crate::test_support::isolated_test(
        root.path(),
        "execution::tests::overload::moved_chat_restore_child",
    );
    assert!(
        guard_within(2 * HANG_LIMIT, "the command's exit", command.status())
            .await
            .unwrap()
            .success()
    );
}

const STEP_LIMIT_MS: &str = "SHOAL_TEST_STEP_LIMIT_MS";

#[tokio::test]
async fn a_moved_chat_restore_that_hangs_names_its_step() {
    use tokio::io::AsyncBufReadExt as _;
    let root = tempfile::tempdir().unwrap();
    let held = fs::File::create(root.path().join(FIXTURE_LOCK)).unwrap();
    held.lock().unwrap();
    let mut command = crate::test_support::isolated_test(
        root.path(),
        "execution::tests::overload::moved_chat_restore_child",
    );
    command
        .env("TMPDIR", root.path())
        .env(STEP_LIMIT_MS, "1")
        .stderr(std::process::Stdio::piped());
    let mut child = command.spawn().unwrap();
    let mut lines = tokio::io::BufReader::new(child.stderr.take().unwrap()).lines();
    // The limit may pass before the child reaches the lock or after it.
    guard("the child's report of the lock", async {
        loop {
            let line = lines.next_line().await.unwrap();
            let line = line.expect("the child ended without naming the lock");
            if line.ends_with(": waiting for the fixture lock") {
                break;
            }
        }
    })
    .await;
    child.kill().await.unwrap();
}

/// The restore that continues a chat on the machine a move took it to, as
/// the agent queue runs it there once the move tells the chat where it is.
#[tokio::test]
#[ignore = "isolated restore launched by the moved chat restore test"]
async fn moved_chat_restore_child() {
    if std::env::var_os("SHOAL_TEST_HELPER").is_none() {
        return;
    }
    let limit = std::env::var(STEP_LIMIT_MS).map_or(HANG_LIMIT, |limit| {
        Duration::from_millis(limit.parse().unwrap())
    });
    let steps = Steps::watch(limit, "starting");
    let (_root, manager, workspace, serving) = fixture_reporting(&steps).await;
    steps.reach("reading the repository");
    let paths = CommandPaths::new(manager.paths.clone(), None);
    let checkout = manager
        .repositories
        .repository(workspace.repository_id())
        .await
        .unwrap()
        .path;
    fs::write(
        checkout.join(".shoal.toml"),
        "[agents.profiles.claude]\ncommand = ['claude-fixture', '{args}']\n",
    )
    .unwrap();
    steps.reach("starting the chat");
    let chat = manager
        .start_chat(
            workspace.repository_id().clone().into(),
            "talk".into(),
            "claude".into(),
            None,
        )
        .await
        .unwrap();
    let moved = "Your space moved here from machine shoal; your session continues on this machine.";
    steps.reach("queueing the alert");
    (manager.agents)
        .queue_agent_message(&*manager, &chat.id, AlertKind::SpaceMoved, moved.into())
        .await
        .unwrap();
    steps.reach("reading the chat's records");
    let records = crate::homes::records(&paths, &SpaceSelector::id(&chat.id))
        .await
        .unwrap();
    let session = "s1".into();
    let restored = crate::execution::Restored {
        mode: &crate::model::chat_mode(),
        ..restored("claude", Some(&session))
    };
    let idle = shoal_core::execution::recovery::Ending {
        stop: None,
        turn: Some(crate::state::AgentState::Idle),
        prompt: None,
    };

    steps.reach("resolving the restore");
    let recovery = crate::execution::restore::resolve(
        crate::caller::Caller::of(&paths),
        records.home(),
        restored,
        None,
        idle,
    )
    .await
    .unwrap();

    steps.reach("shutting down");
    let prompt = recovery.command.last().unwrap().to_string_lossy();
    assert!(
        prompt.contains(&format!("- space_moved from Shoal: {moved}")),
        "{prompt}"
    );
    serving.abort();
}

#[tokio::test]
async fn a_restored_chat_trusts_the_directories_it_gets() {
    let root = tempfile::tempdir().unwrap();
    let mut command = crate::test_support::isolated_test(
        root.path(),
        "execution::tests::overload::chat_restore_trust_child",
    );
    assert!(
        guard_within(2 * HANG_LIMIT, "the command's exit", command.status())
            .await
            .unwrap()
            .success()
    );
}

#[tokio::test]
#[ignore = "isolated restore launched by the chat restore trust test"]
async fn chat_restore_trust_child() {
    if std::env::var_os("SHOAL_TEST_HELPER").is_none() {
        return;
    }
    let (_root, manager, workspace, serving) = fixture().await;
    let paths = CommandPaths::new(manager.paths.clone(), None);
    let chat = manager
        .start_chat(
            workspace.repository_id().clone().into(),
            "talk".into(),
            "claude".into(),
            None,
        )
        .await
        .unwrap();
    let workspaces_dir = fs::canonicalize(workspace.path.parent().unwrap()).unwrap();
    let trusted = || {
        let config = fs::read_to_string(paths.home.join(".claude.json")).unwrap_or_default();
        let config: serde_json::Value = serde_json::from_str(&config).unwrap_or_default();
        config["projects"][workspaces_dir.to_str().unwrap()]["hasTrustDialogAccepted"]
            == serde_json::Value::Bool(true)
    };
    // The fixture starts the chat's agent without a launch's trust, as a
    // repository registered since the launch would be.
    assert!(!trusted());

    let restored = crate::execution::Restored {
        mode: &crate::model::chat_mode(),
        ..restored("claude", None)
    };
    let records = crate::homes::records(&paths, &SpaceSelector::id(&chat.id))
        .await
        .unwrap();
    crate::execution::resolve_trusted(
        crate::caller::Caller::of(&paths),
        &records,
        restored,
        None,
        Default::default(),
    )
    .await
    .unwrap();
    assert!(trusted());
    serving.abort();
}

#[tokio::test]
#[ignore = "isolated recovery lookup launched by built-in restore test"]
async fn built_in_restore_child() {
    if std::env::var_os("SHOAL_TEST_HELPER").is_none() {
        return;
    }
    let (_root, manager, workspace, serving) = fixture().await;
    // The daemon as the workspace's wrapper reaches it.
    let paths = CommandPaths::new(manager.paths.clone(), None);
    let space = crate::model::Space::from(workspace.clone());
    let home = crate::agents::AgentHome {
        space: &space,
        repository: None,
    };
    fs::write(
        workspace.path.join(".shoal.toml"),
        "[agents.profiles.codex]\ncommand = ['codex-fixture', '{args}']\n[agents.profiles.claude]\ncommand = ['claude-fixture', '{args}']\n",
    )
    .unwrap();
    let codex = [
        "codex-fixture",
        "resume",
        "--last",
        "--cd",
        ".",
        "-c",
        "features.worktrees=false",
    ];
    for (agent, handoff, restore) in [
        ("codex", None, &codex[..]),
        ("claude", None, &["claude-fixture", "--continue"][..]),
        ("codex", Some("handoff"), &codex[..]),
        (
            "claude",
            Some("handoff"),
            &["claude-fixture", "--continue"][..],
        ),
    ] {
        let recovery = crate::execution::restore::resolve(
            crate::caller::Caller::of(&paths),
            home,
            restored(agent, None),
            handoff,
            Default::default(),
        )
        .await
        .unwrap();
        assert!(recovery.automatic);
        assert_eq!(recovery.handoff_delivered, handoff.is_some());
        // Restored sessions keep receiving agent messages and may work in
        // `/tmp`, the default agent directory, and the child workspaces
        // beside theirs.
        let directory = workspace.path.parent().unwrap();
        let tools = crate::ai::tools(&Default::default());
        let tool = &tools[agent];
        let directories = [fs::canonicalize("/tmp").unwrap(), directory.to_path_buf()];
        let launch_args = crate::agents::hook_args(tool.integration, (&workspace).into(), false)
            .unwrap()
            .into_iter()
            .chain(
                directories
                    .iter()
                    .flat_map(|directory| tool.launch.arguments.add_dir_args(directory)),
            );
        // The restored session is told its mode's rules again, after its
        // resume arguments.
        let target = crate::protocol::ConfigTarget::Space(SpaceSelector::id(&workspace.id));
        let settings = crate::settings::of(&paths, target).await.unwrap();
        let rules = crate::agents::restored_instruction_args(
            (&settings, crate::agents::TypedPrompts::Unavailable),
            &agent.into(),
            home,
            &"worker".into(),
        );
        assert!(!rules.is_empty());
        let expected: Vec<std::ffi::OsString> = restore
            .iter()
            .map(std::ffi::OsString::from)
            .chain(rules)
            .chain(launch_args)
            .collect();
        let (prompt, arguments) = recovery.command.split_last().unwrap();
        assert_eq!(arguments, expected);
        if let Some(handoff) = handoff {
            assert!(
                prompt
                    .to_string_lossy()
                    .ends_with(&format!("\n\n{handoff}")),
                "{prompt:?}"
            );
        }
    }
    // A reported session is resumed by its ID.
    for (agent, restore) in [
        ("codex", &["codex-fixture", "resume", "s1", "--cd", "."][..]),
        ("claude", &["claude-fixture", "--resume", "s1"][..]),
    ] {
        let recovery = crate::execution::restore::resolve(
            crate::caller::Caller::of(&paths),
            home,
            restored(agent, Some(&"s1".into())),
            None,
            Default::default(),
        )
        .await
        .unwrap();
        let restore = restore.iter().map(std::ffi::OsString::from);
        assert!(recovery.command.starts_with(&restore.collect::<Vec<_>>()));
    }
    // An agent restored in a mode of its repository's own is told that
    // mode's rules again, but not the instructions its first message had.
    fs::write(
        workspace.path.join(".shoal.toml"),
        "[agents.profiles.codex]\ncommand = ['codex-fixture', '{args}']\n\
         [agents.profiles.claude]\ncommand = ['claude-fixture', '{args}']\n\
         [modes.triage]\nrules = ['triage']\ninstructions = 'Label it.'\n\
         [rules.triage]\ntext = 'Triage {branch}'\n",
    )
    .unwrap();
    let session = "s1".into();
    let triage = crate::execution::Restored {
        mode: &"triage".into(),
        ..restored("claude", Some(&session))
    };
    let recovery = crate::execution::restore::resolve(
        crate::caller::Caller::of(&paths),
        home,
        triage,
        None,
        Default::default(),
    )
    .await
    .unwrap();
    let told =
        |text: &str| (recovery.command.iter()).any(|arg| arg.to_string_lossy().contains(text));
    assert!(told("\n\nTriage load"), "{:?}", recovery.command);
    assert!(!told("Label it."), "{:?}", recovery.command);
    // A restore keeps the model and effort the agent ran with.
    let model = crate::agent::ModelChoice {
        model: Some("m1".into()),
        effort: Some("high".into()),
    };
    for (agent, restore) in [
        (
            "codex",
            &[
                "codex-fixture",
                "resume",
                "s1",
                "--cd",
                ".",
                "-m",
                "m1",
                "-c",
                "model_reasoning_effort=\"high\"",
            ][..],
        ),
        (
            "claude",
            &[
                "claude-fixture",
                "--resume",
                "s1",
                "--model",
                "m1",
                "--effort",
                "high",
            ][..],
        ),
    ] {
        let agent = crate::agent::Agent::from(agent);
        let restored = crate::execution::Restored {
            mode: &WORKER,
            narrowing: Default::default(),
            agent: &agent,
            model: &model,
            session: Some(&"s1".into()),
        };
        let recovery = crate::execution::restore::resolve(
            crate::caller::Caller::of(&paths),
            home,
            restored,
            None,
            Default::default(),
        )
        .await
        .unwrap();
        let restore = restore.iter().map(std::ffi::OsString::from);
        assert!(
            recovery.command.starts_with(&restore.collect::<Vec<_>>()),
            "{:?}",
            recovery.command
        );
        assert_eq!(recovery.model, model);
    }
    let unsupported = crate::execution::restore::resolve(
        crate::caller::Caller::of(&paths),
        home,
        restored("custom", None),
        None,
        Default::default(),
    )
    .await
    .unwrap();
    assert!(!unsupported.automatic);
    assert!(unsupported.command.is_empty());
    fs::write(
        workspace.path.join(".shoal.toml"),
        "[agents.profiles.codex]\nresume_command = ['saved-session', 'specific-id']\n",
    )
    .unwrap();
    let overridden = crate::execution::restore::resolve(
        crate::caller::Caller::of(&paths),
        home,
        restored("codex", None),
        Some("handoff"),
        Default::default(),
    )
    .await
    .unwrap();
    assert!(overridden.automatic);
    assert!(!overridden.handoff_delivered);
    assert_eq!(
        overridden.command,
        ["saved-session", "specific-id"].map(std::ffi::OsString::from)
    );
    fs::write(
        workspace.path.join(".shoal.toml"),
        "[agents.profiles.codex]\nresume_command = ['saved-session', '--', '{prompt}']\n",
    )
    .unwrap();
    let prompted = crate::execution::restore::resolve(
        crate::caller::Caller::of(&paths),
        home,
        restored("codex", None),
        Some("handoff"),
        Default::default(),
    )
    .await
    .unwrap();
    assert!(prompted.handoff_delivered);
    let [program, separator, prompt] = &prompted.command[..] else {
        panic!("{:?}", prompted.command);
    };
    assert_eq!([program, separator], ["saved-session", "--"]);
    assert!(
        prompt.to_string_lossy().ends_with("\n\nhandoff"),
        "{prompt:?}"
    );
    let prompted = crate::execution::restore::resolve(
        crate::caller::Caller::of(&paths),
        home,
        restored("codex", None),
        None,
        Default::default(),
    )
    .await
    .unwrap();
    assert!(!prompted.handoff_delivered);
    let [program, separator, prompt] = &prompted.command[..] else {
        panic!("{:?}", prompted.command);
    };
    assert_eq!([program, separator], ["saved-session", "--"]);
    assert!(!prompt.to_string_lossy().contains("handoff"), "{prompt:?}");
    // A configured resume command gets the model ahead of its prompt.
    let model = crate::agent::ModelChoice {
        model: Some("m1".into()),
        effort: None,
    };
    let (codex, custom) = (
        crate::agent::Agent::from("codex"),
        crate::agent::Agent::from("custom"),
    );
    let with_model = |agent| crate::execution::Restored {
        mode: &WORKER,
        narrowing: Default::default(),
        agent,
        model: &model,
        session: None,
    };
    let kept = crate::execution::restore::resolve(
        crate::caller::Caller::of(&paths),
        home,
        with_model(&codex),
        None,
        Default::default(),
    )
    .await
    .unwrap();
    assert_eq!(
        kept.command[..4],
        ["saved-session", "-m", "m1", "--"].map(std::ffi::OsString::from)
    );
    // A tool that cannot take it refuses the restore, which waits.
    let refused = crate::execution::restore::resolve(
        crate::caller::Caller::of(&paths),
        home,
        with_model(&custom),
        None,
        Default::default(),
    );
    assert!(refused.await.is_err());
    // So does the restore of an agent config turns off.
    let config = fs::read_to_string(workspace.path.join(".shoal.toml")).unwrap();
    fs::write(
        workspace.path.join(".shoal.toml"),
        format!("{config}enabled = false\n"),
    )
    .unwrap();
    let off = crate::execution::restore::resolve(
        crate::caller::Caller::of(&paths),
        home,
        with_model(&codex),
        None,
        Default::default(),
    );
    assert!(off.await.is_err());
    fs::write(workspace.path.join(".shoal.toml"), config).unwrap();
    // A restore tells the session why and when it stopped.
    let stop = shoal_core::execution::recovery::Stop {
        cause: Some(shoal_protocol::agent_ends::EndCause::Pressure {
            load: shoal_protocol::agent_ends::Load::Memory,
            reading: None,
        }),
        at: None,
    };
    let mut ending = shoal_core::execution::recovery::Ending {
        stop: Some(&stop),
        turn: None,
        prompt: None,
    };
    let told = crate::execution::restore::resolve(
        crate::caller::Caller::of(&paths),
        home,
        restored("codex", None),
        None,
        ending,
    )
    .await
    .unwrap();
    let [_, _, prompt] = &told.command[..] else {
        panic!("{:?}", told.command);
    };
    assert!(
        prompt
            .to_string_lossy()
            .contains("(critical memory pressure)"),
        "{prompt:?}"
    );
    // One stopped between turns waits, without the argument its prompt
    // would have been.
    ending.turn = Some(crate::state::AgentState::Idle);
    let waits = crate::execution::restore::resolve(
        crate::caller::Caller::of(&paths),
        home,
        restored("codex", None),
        None,
        ending,
    )
    .await
    .unwrap();
    let [program, separator] = &waits.command[..] else {
        panic!("{:?}", waits.command);
    };
    assert_eq!([program, separator], ["saved-session", "--"]);
    // A built-in resume between turns opens with the updates that wait for
    // it, which its hook acknowledges.
    fs::write(
        workspace.path.join(".shoal.toml"),
        "[agents.profiles.codex]\ncommand = ['codex-fixture', '{args}']\n",
    )
    .unwrap();
    let opens = async || {
        let resolved = crate::execution::restore::resolve(
            crate::caller::Caller::of(&paths),
            home,
            restored("codex", None),
            None,
            ending,
        );
        let command = resolved.await.unwrap().command;
        command.last().unwrap().to_string_lossy().into_owned()
    };
    assert!(!shoal_terminal::submitted_by_shoal(&opens().await));
    let space = SpaceSelector::id(&workspace.id);
    let message = manager.coordination.send_space_message(
        &*manager,
        shoal_daemon::test_daemon::Caller::root(),
        &space,
        "Review requested".into(),
        Vec::new(),
    );
    message.await.unwrap();
    let prompt = opens().await;
    assert!(shoal_terminal::submitted_by_shoal(&prompt), "{prompt}");
    assert!(prompt.contains("Review requested"), "{prompt}");
    serving.abort();
}

#[track_caller]
fn wait_restore_queued(manager: &Manager) -> impl Future<Output = ()> + '_ {
    guard("the queue entry", async move {
        let mut changed = shoal_store::test_support::watches::Commits::new(&manager.store);
        while !manager
            .agents
            .queue_entries(&*manager)
            .await
            .unwrap()
            .iter()
            .any(|entry| entry.kind == crate::state::QueueKind::Restore)
        {
            changed.next().await;
        }
    })
}

async fn queue_is_empty(manager: &Manager) -> bool {
    manager
        .agents
        .queue_entries(manager)
        .await
        .unwrap()
        .is_empty()
}

#[tokio::test]
#[ignore = "isolated tracked wrapper launched by overload tests"]
async fn tracked_agent_child() {
    if std::env::var_os("SHOAL_TEST_HELPER").is_none() {
        return;
    }
    run_tracked_agent(
        "trap 'exit 0' TERM; touch started; while :; do sleep 1; done",
        None,
    )
    .await;
}

/// An agent that keeps running when stopped. Once the stop reaches it, it
/// suspends its parent, the wrapper, and writes `terminated`, so the wrapper
/// stays where the stop reached the agent.
#[tokio::test]
#[ignore = "isolated tracked wrapper launched by overload tests"]
async fn tracked_agent_holding_on() {
    if std::env::var_os("SHOAL_TEST_HELPER").is_none() {
        return;
    }
    run_tracked_agent(
        "trap 'kill -STOP $PPID; touch terminated' TERM; touch started; while :; do sleep 1; done",
        None,
    )
    .await;
}

/// Like `tracked_agent_child`, with a background command in its own process
/// group, as Claude Code runs shell commands. It writes its PID to `background`
/// and keeps running in Python: macOS hides platform binaries' environments.
#[tokio::test]
#[ignore = "isolated tracked wrapper launched by overload tests"]
async fn tracked_agent_with_background_child() {
    if std::env::var_os("SHOAL_TEST_HELPER").is_none() {
        return;
    }
    run_tracked_agent(
        &with_background("touch started; while :; do sleep 1; done"),
        None,
    )
    .await;
}

/// Like `tracked_agent_with_background_child`, but the agent exits on its own
/// once the test creates `exit`, leaving its background command running.
#[tokio::test]
#[ignore = "isolated tracked wrapper launched by overload tests"]
async fn tracked_agent_exiting_with_background_child() {
    if std::env::var_os("SHOAL_TEST_HELPER").is_none() {
        return;
    }
    let script = with_background("touch started; while [ ! -e exit ]; do sleep 1; done");
    run_tracked_agent(&script, None).await;
}

/// An agent that exits on its own once the test creates `exit`.
#[tokio::test]
#[ignore = "isolated tracked wrapper launched by overload tests"]
async fn tracked_agent_exiting_child() {
    if std::env::var_os("SHOAL_TEST_HELPER").is_none() {
        return;
    }
    let script = "trap 'exit 0' TERM; touch started; while [ ! -e exit ]; do sleep 1; done";
    run_tracked_agent(script, None).await;
}

fn with_background(script: &str) -> String {
    concat!(
        "trap 'exit 0' TERM; python3 -c \"",
        "import os, time; os.setpgid(0, 0); ",
        "open('background.tmp', 'w').write(str(os.getpid())); ",
        "os.rename('background.tmp', 'background'); ",
        "time.sleep(300)\" & ",
    )
    .to_owned()
        + script
}

async fn run_tracked_agent(script: &str, queue_entry: Option<QueueEntryId>) {
    let home = std::env::var_os("HOME").unwrap();
    let wrapper = super::Wrapper::at(std::path::Path::new(&home), queue_entry);
    let id = SpaceSelector::Id(std::env::var("SHOAL_TEST_WORKSPACE").unwrap().into());
    let code = crate::execution::run(
        wrapper.caller(),
        id,
        vec!["sh".into(), "-c".into(), script.into()],
        Some(shoal_protocol::executions::TrackedAgent::named("fixture")),
    )
    .await
    // A daemon crash ends the wrapper with an error, as it does a real one.
    .unwrap_or_else(|error| {
        eprintln!("shoal: {error:#}");
        1
    });
    std::process::exit(code);
}

#[tokio::test]
#[ignore = "isolated tracked command launched by the stop test"]
async fn tracked_command_child() {
    if std::env::var_os("SHOAL_TEST_HELPER").is_none() {
        return;
    }
    let wrapper = super::Wrapper::here(None);
    let id = SpaceSelector::Id(std::env::var("SHOAL_TEST_WORKSPACE").unwrap().into());
    let code = crate::execution::run_command(
        wrapper.caller(),
        id,
        vec![
            "sh".into(),
            "-c".into(),
            "trap 'exit 0' TERM; touch command-started; while :; do sleep 1; done".into(),
        ],
        None,
    )
    .await
    .unwrap();
    std::process::exit(code);
}

#[tokio::test]
async fn an_agent_that_exits_keeps_the_turn_it_ended_in_with_its_last_session() {
    let (_root, manager, workspace, serving) = fixture().await;
    let test = "execution::tests::overload::tracked_agent_exiting_child";
    let agent = launch_child(&manager, &workspace, test);
    wait_started(&manager, &workspace).await;
    // It reports itself idle between turns, then exits.
    report_session(&manager, &workspace, "idle-session").await;
    fs::write(workspace.path.join("exit"), "").unwrap();
    assert_eq!(guard("the agent's exit", agent).await.unwrap().unwrap(), 0);
    let last = last_sessions(&manager, &workspace).await;
    let [last] = &last[..] else {
        panic!("{last:?}");
    };
    assert_eq!(last.turn, Some(crate::state::AgentState::Idle));
    assert!(!last.ending().mid_turn());
    serving.abort();
}

#[tokio::test]
async fn an_agent_whose_terminal_closes_is_saved_as_stopped() {
    let (_root, manager, workspace, serving) = fixture().await;
    let agent = launch(&manager, &workspace);
    wait_started(&manager, &workspace).await;
    report_session(&manager, &workspace, "closed-session").await;
    let wrapper = manager
        .spaces
        .inspect_workspace(&*manager, &SpaceSelector::id(&workspace.id))
        .await
        .unwrap()
        .executions[0]
        .wrapper
        .clone()
        .unwrap();
    crate::process::identity::signal(&wrapper, Signal::HUP).unwrap();
    assert_eq!(
        guard("the agent's exit", agent).await.unwrap().unwrap(),
        129
    );
    assert_eq!(last_sessions(&manager, &workspace).await, []);
    let saved = manager.agents.saved(&workspace.id).await.unwrap();
    let record = manager
        .agents
        .saved_record(&saved.agents[0].id)
        .await
        .unwrap();
    let cause = record.cause.as_ref().map(ToString::to_string);
    assert_eq!(cause.as_deref(), Some("its terminal closed"));
    assert_eq!(record.session, Some("closed-session".into()));
    serving.abort();
}

/// An agent a SIGKILL from outside Shoal ends, as the OOM killer's, did not
/// choose to quit: it is saved for the agent queue to restore, not kept as a
/// last session.
#[tokio::test]
async fn an_agent_killed_from_outside_is_saved_for_its_restore() {
    let (_root, manager, workspace, serving) = fixture().await;
    let agent = launch(&manager, &workspace);
    wait_started(&manager, &workspace).await;
    report_session(&manager, &workspace, "killed-session").await;
    let execution = manager
        .spaces
        .inspect_workspace(&*manager, &SpaceSelector::id(&workspace.id))
        .await
        .unwrap()
        .executions
        .remove(0);
    // The agent's own process group, which the wrapper does not stop.
    signal_agent(&execution, Signal::KILL);
    assert_eq!(
        guard("the agent's exit", agent).await.unwrap().unwrap(),
        128 + Signal::KILL.as_raw()
    );
    assert_eq!(last_sessions(&manager, &workspace).await, []);
    let record = manager.agents.saved_record(&execution.id).await.unwrap();
    assert_eq!(record.session, Some("killed-session".into()));
    // The daemon's queue turns the wrapper's restore request into an entry
    // once the execution ends, so the request itself may already be gone.
    wait_restore_queued(&manager).await;
    let restores: Vec<_> = (manager.agents.queue_entries(&*manager).await.unwrap())
        .into_iter()
        .filter(|entry| entry.kind == crate::state::QueueKind::Restore)
        .map(|entry| entry.execution)
        .collect();
    assert_eq!(restores, [Some(execution.id)]);
    serving.abort();
}

/// A shutdown terminates the wrapper and may kill it before it reports its
/// agent's stop. Reconciliation saves the agent once its processes are gone,
/// for `shoal resume`: an end it cannot tell from its user quitting the
/// agent brings nothing back on its own.
#[tokio::test]
async fn an_agent_whose_wrapper_ends_unreported_is_saved_by_reconciliation() {
    let (_root, manager, workspace, serving) = fixture().await;
    let agent = launch_child(
        &manager,
        &workspace,
        "execution::tests::overload::tracked_agent_holding_on",
    );
    wait_started(&manager, &workspace).await;
    report_session(&manager, &workspace, "ending-session").await;
    let execution = manager
        .spaces
        .inspect_workspace(&*manager, &SpaceSelector::id(&workspace.id))
        .await
        .unwrap()
        .executions
        .remove(0);
    // The daemon keeps the agent's name, which its session needs without a record.
    let id = execution.id.clone();
    let agent_name = execution_agent(&manager, id).await;
    assert_eq!(
        agent_name.as_ref().map(|agent| agent.name()),
        Some("fixture")
    );
    let wrapper = execution.wrapper.clone().unwrap();
    crate::process::identity::signal(&wrapper, Signal::TERM).unwrap();
    // The agent traps the stop the wrapper sends it and suspends the wrapper
    // before it reports the stop.
    guard("the termination", async {
        while !workspace.path.join("terminated").is_file() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await;
    crate::process::identity::signal(&wrapper, Signal::KILL).unwrap();
    assert_eq!(
        guard("the agent's exit", agent).await.unwrap().unwrap(),
        128 + Signal::KILL.as_raw()
    );
    // The killed wrapper's agent group, which nothing else stops. A scan
    // that still sees it leaves the agent to a later pass.
    signal_agent(&execution, Signal::KILL);
    let group = execution.group_id.unwrap();
    guard(
        "the group's exit",
        crate::process::identity::group_exited(group),
    )
    .await
    .unwrap();
    guard("the unknown execution state", async {
        while only_execution_record(&manager, &workspace).await.state
            != crate::state::ExecutionState::Unknown
        {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await;
    (manager.agents)
        .reconcile_interrupted_agents(&*manager)
        .await
        .unwrap();
    let record = manager.agents.saved_record(&execution.id).await.unwrap();
    assert_eq!(record.agent, "fixture");
    assert_eq!(
        record.cause,
        Some(shoal_protocol::agent_ends::EndCause::Unreported)
    );
    assert_eq!(record.session, Some("ending-session".into()));
    let requested = manager.agents.restore_requests_of(&workspace.id).await;
    assert!(requested.is_empty(), "{requested:?}");
    serving.abort();
}

#[tokio::test]
async fn overload_restores_the_configured_session_and_keeps_waiting_execution_owned() {
    let (_root, manager, workspace, serving) = fixture().await;
    fs::write(
        workspace.path.join("resume.sh"),
        "#!/bin/sh\nprintf restored > restored\nexit 7\n",
    )
    .unwrap();
    let launched = launch(&manager, &workspace);
    wait_started(&manager, &workspace).await;
    let monitor = manager.gates.operation().await;
    assert!(
        manager
            .agents
            .stop_for_overload(
                &*manager,
                shoal_daemon::test_daemon::Pressure::Memory(
                    shoal_protocol::test_support::pressure::IN_USE
                )
            )
            .await
    );
    drop(monitor);
    wait_paused(&manager, &workspace).await;
    wait_restore_queued(&manager).await;
    // The queued restore may wait indefinitely, so an update gets through.
    update_gets_through(&manager).await;
    assert!(!launched.is_finished());
    assert!(!workspace.path.join("restored").exists());
    let epoch = manager.agents.overload_recovery().epoch();
    manager.agents.overload_recovery().publish(Some(epoch));
    assert_eq!(
        guard("the launched agent's exit", launched)
            .await
            .unwrap()
            .unwrap(),
        7
    );
    // The restored agent took over the slot its restore kept.
    assert!(queue_is_empty(&manager).await);
    drop(guard("the gates' quiescence", manager.gates.quiesce()).await);
    assert!(!manager.agents.saved_pending(&workspace.id).await);
    assert_eq!(
        fs::read_to_string(workspace.path.join("restored")).unwrap(),
        "restored"
    );
    assert!(
        manager
            .spaces
            .inspect_workspace(&*manager, &SpaceSelector::id(&workspace.id))
            .await
            .unwrap()
            .executions
            .is_empty()
    );
    assert!(
        manager
            .notifications
            .list(false, 10)
            .await
            .unwrap()
            .iter()
            .any(|event| event.kind == AlertKind::AgentResumed)
    );
    serving.abort();
}

#[tokio::test]
async fn overload_restores_a_chats_agent_as_a_workspaces() {
    let (_root, manager, workspace, serving) = fixture().await;
    let (chat, checkout) = chat_fixture(&manager, &workspace).await;
    let site = Site {
        id: &chat.id,
        dir: &checkout,
    };
    let mut command = crate::test_support::isolated_test(
        &manager.paths.home,
        "execution::tests::overload::tracked_agent_child",
    );
    command.env("SHOAL_TEST_WORKSPACE", &chat.id);
    let launched = run_child(command);
    wait_started(&manager, site).await;
    assert!(
        manager
            .agents
            .stop_for_overload(
                &*manager,
                shoal_daemon::test_daemon::Pressure::Memory(
                    shoal_protocol::test_support::pressure::IN_USE
                )
            )
            .await
    );
    wait_paused(&manager, site).await;
    wait_restore_queued(&manager).await;
    let epoch = manager.agents.overload_recovery().epoch();
    manager.agents.overload_recovery().publish(Some(epoch));
    assert_eq!(
        guard("the launched agent's exit", launched)
            .await
            .unwrap()
            .unwrap(),
        0
    );
    assert_eq!(
        fs::read_to_string(checkout.join("restored")).unwrap(),
        "restored"
    );
    serving.abort();
}

/// A permission change made while the wrapper waits reaches the agent it
/// restores, which the space then records as a new wrapper's start would.
#[tokio::test]
async fn a_waiting_wrapper_restores_its_agent_under_a_permission_change() {
    let (_root, manager, workspace, serving) = fixture().await;
    let launched = launch(&manager, &workspace);
    wait_started(&manager, &workspace).await;
    assert!(
        manager
            .agents
            .stop_for_overload(
                &*manager,
                shoal_daemon::test_daemon::Pressure::Memory(
                    shoal_protocol::test_support::pressure::IN_USE
                )
            )
            .await
    );
    wait_paused(&manager, &workspace).await;
    wait_restore_queued(&manager).await;
    let execution = only_execution(&manager, &workspace).await;
    let change = crate::config::permissions::PermissionChange::assigned("push=propose").unwrap();
    let agents = [crate::protocol::SavedAgent {
        workspace: SpaceSelector::id(&workspace.id),
        execution: execution.clone(),
    }];
    let targets = shoal_daemon::test_daemon::PermissionTargets {
        agents: &agents,
        launches: &[],
    };
    (manager.agents.change_stopped_permissions(
        &*manager,
        targets,
        &change,
        shoal_daemon::test_daemon::Caller::root(),
    ))
    .await
    .unwrap();
    let epoch = manager.agents.overload_recovery().epoch();
    manager.agents.overload_recovery().publish(Some(epoch));
    assert_eq!(
        guard("the launched agent's exit", launched)
            .await
            .unwrap()
            .unwrap(),
        0
    );
    assert!(workspace.path.join("restored").is_file());
    let recorded = manager.spaces.workspace_by_id(&workspace.id).await.unwrap();
    assert_eq!(recorded.narrowing, change.applied_to(Default::default()));
    serving.abort();
}

/// A wrapper that cannot start the agent it restores, as one whose binary an
/// upgrade removed cannot, leaves the restore to the agent queue instead of
/// keeping the agent as one that exited on its own.
#[tokio::test]
async fn a_restore_its_wrapper_fails_to_start_waits_in_the_agent_queue() {
    let (_root, manager, workspace, serving) = fixture().await;
    let launched = launch(&manager, &workspace);
    wait_started(&manager, &workspace).await;
    let execution = manager
        .spaces
        .inspect_workspace(&*manager, &SpaceSelector::id(&workspace.id))
        .await
        .unwrap()
        .executions
        .remove(0)
        .id;
    assert!(
        manager
            .agents
            .stop_for_overload(
                &*manager,
                shoal_daemon::test_daemon::Pressure::Memory(
                    shoal_protocol::test_support::pressure::IN_USE
                )
            )
            .await
    );
    wait_paused(&manager, &workspace).await;
    wait_restore_queued(&manager).await;
    fs::remove_file(workspace.path.join("resume.sh")).unwrap();
    let epoch = manager.agents.overload_recovery().epoch();
    manager.agents.overload_recovery().publish(Some(epoch));
    assert_ne!(
        guard("the launched agent's exit", launched)
            .await
            .unwrap()
            .unwrap(),
        0
    );
    let entries = manager.agents.queue_entries(&*manager).await.unwrap();
    let restore = entries.iter().find(|entry| {
        entry.execution.as_ref().map(ExecutionId::as_str) == Some(execution.as_str())
    });
    assert_eq!(
        restore.map(|entry| entry.kind),
        Some(crate::state::QueueKind::Restore)
    );
    assert!(manager.agents.saved_record(&execution).await.is_some());
    assert_eq!(last_sessions(&manager, &workspace).await, []);
    let messages: Vec<_> = manager
        .notifications
        .list(false, 10)
        .await
        .unwrap()
        .into_iter()
        .filter(|event| event.kind == AlertKind::AgentExited)
        .map(|event| event.message)
        .collect();
    assert_eq!(messages.len(), 1, "{messages:?}");
    let error = restore_failure(&manager)
        .await
        .expect("the wrapper's error");
    assert!(error.contains("launch workspace command"), "{error}");
    assert!(messages[0].contains(&error), "{}", messages[0]);
    serving.abort();
}

/// The daemon records it before it acknowledges the wrapper's end.
async fn restore_failure(manager: &Manager) -> Option<String> {
    use shoal_protocol::events::{EventItem, EventKind};
    let events = manager.space_events(None, 100).await.unwrap();
    let failed = events.into_iter().rev().find_map(|item| match item {
        EventItem::Event(event) if event.details.kind() == EventKind::RestoreFailed => {
            Some(event.details)
        }
        _ => None,
    });
    failed.expect("a restore_failed event").error
}

#[tokio::test]
async fn an_idle_agent_waiting_for_an_update_lets_a_daemon_update_through() {
    let (_root, manager, workspace, serving) = fixture().await;
    let launched = launch(&manager, &workspace);
    wait_started(&manager, &workspace).await;
    let id = manager
        .spaces
        .inspect_workspace(&*manager, &SpaceSelector::id(&workspace.id))
        .await
        .unwrap()
        .executions[0]
        .id
        .clone();
    manager
        .agents
        .set_agent_state(
            &*manager,
            &SpaceSelector::id(&workspace.id),
            crate::state::AgentState::Idle,
            Some(id.clone()),
            None,
        )
        .await
        .unwrap();
    let monitor = manager.gates.operation().await;
    assert!(
        manager
            .agents
            .stop_for_overload(
                &*manager,
                shoal_daemon::test_daemon::Pressure::Memory(
                    shoal_protocol::test_support::pressure::IN_USE
                )
            )
            .await
    );
    drop(monitor);
    wait_paused(&manager, &workspace).await;
    wait_restore_queued(&manager).await;
    // Waiting for an update lets go of the hold once its processes stopped.
    update_gets_through(&manager).await;
    assert!(!launched.is_finished());
    // The fixture runs no disk monitor; a reading finds the space free.
    let generation = manager.config_state.generation();
    manager.config_state.publish_disk_reading(Some(generation));
    manager
        .coordination
        .send_space_message(
            &*manager,
            shoal_daemon::test_daemon::Caller::root(),
            &SpaceSelector::id(&workspace.id),
            "Review requested".into(),
            Vec::new(),
        )
        .await
        .unwrap();
    assert_eq!(
        guard("the launched agent's exit", launched)
            .await
            .unwrap()
            .unwrap(),
        0
    );
    assert_eq!(
        fs::read_to_string(workspace.path.join("restored")).unwrap(),
        "restored"
    );
    assert!(
        manager
            .notifications
            .list(false, 10)
            .await
            .unwrap()
            .iter()
            .any(|event| event.message.ends_with("for an update"))
    );
    serving.abort();
}

/// A waiting wrapper whose terminal closes leaves its agent's restore to the
/// agent queue, which starts it elsewhere once the execution has ended.
#[tokio::test]
async fn a_waiting_agent_whose_terminal_closes_leaves_its_restore_to_the_queue() {
    let (_root, manager, workspace, serving) = fixture().await;
    let launched = launch(&manager, &workspace);
    wait_started(&manager, &workspace).await;
    let execution = manager
        .spaces
        .inspect_workspace(&*manager, &SpaceSelector::id(&workspace.id))
        .await
        .unwrap()
        .executions
        .remove(0);
    manager
        .agents
        .set_agent_state(
            &*manager,
            &SpaceSelector::id(&workspace.id),
            crate::state::AgentState::Idle,
            Some(execution.id.clone()),
            None,
        )
        .await
        .unwrap();
    let monitor = manager.gates.operation().await;
    assert!(
        manager
            .agents
            .stop_for_overload(
                &*manager,
                shoal_daemon::test_daemon::Pressure::Memory(
                    shoal_protocol::test_support::pressure::IN_USE
                )
            )
            .await
    );
    drop(monitor);
    wait_paused(&manager, &workspace).await;
    wait_restore_queued(&manager).await;

    // Dispatch, which queues a requested restore once its execution ends and
    // forgets the request, waits while the request is read.
    let gate = manager.agents.claim_admission().await.unwrap();
    let wrapper = execution.wrapper.clone().unwrap();
    crate::process::identity::signal(&wrapper, Signal::HUP).unwrap();

    guard("the launched agent's exit", launched)
        .await
        .unwrap()
        .unwrap();
    let requested: Vec<_> = (manager.agents.restore_requests_of(&workspace.id).await)
        .into_iter()
        .map(|(id, _)| id)
        .collect();
    drop(gate);
    assert_eq!(requested, [execution.id]);
    serving.abort();
}

/// An agent the default disposition of a terminate or hangup signal ends,
/// as one that installs no handler for it.
#[tokio::test]
#[ignore = "isolated tracked wrapper launched by overload tests"]
async fn tracked_agent_dying_child() {
    if std::env::var_os("SHOAL_TEST_HELPER").is_none() {
        return;
    }
    run_tracked_agent("touch started; exec sleep 300", None).await;
}

async fn idle_dying_agent(
    manager: &Manager,
    workspace: &crate::model::Workspace,
) -> (
    tokio::task::JoinHandle<Result<i32>>,
    crate::model::Execution,
) {
    let test = "execution::tests::overload::tracked_agent_dying_child";
    let agent = launch_child(manager, workspace, test);
    wait_started(manager, workspace).await;
    report_session(manager, workspace, "signalled-session").await;
    let execution = only_execution_record(manager, workspace).await;
    manager
        .agents
        .set_agent_state(
            manager,
            &SpaceSelector::id(&workspace.id),
            crate::state::AgentState::Idle,
            Some(execution.id.clone()),
            None,
        )
        .await
        .unwrap();
    (agent, execution)
}

async fn only_execution_record(
    manager: &Manager,
    workspace: &crate::model::Workspace,
) -> crate::model::Execution {
    manager
        .spaces
        .inspect_workspace(manager, &SpaceSelector::id(&workspace.id))
        .await
        .unwrap()
        .executions
        .remove(0)
}

fn signal_agent(execution: &crate::model::Execution, signal: Signal) {
    let group = Pid::from_raw(execution.group_id.unwrap().cast_signed()).unwrap();
    match rustix::process::kill_process_group(group, signal) {
        Ok(()) | Err(Errno::SRCH) => {}
        // macOS answers EPERM for a group of only unreaped zombies.
        Err(Errno::PERM) if cfg!(target_os = "macos") => {}
        Err(error) => panic!("signal the agent's group: {error}"),
    }
}

/// The idle agent of `execution` sleeps: its restore waits in the agent
/// queue for an update, and a merge conflict on its PR starts it.
async fn sleeps_until_an_update(
    manager: &Manager,
    workspace: &crate::model::Workspace,
    execution: &crate::model::Execution,
) {
    let generation = manager.config_state.generation();
    manager.config_state.publish_disk_reading(Some(generation));
    let restore = guard("the restore's queue entry", async {
        loop {
            let entries = manager.agents.queue_entries(&*manager).await.unwrap();
            if let Some(entry) = (entries.into_iter())
                .find(|entry| entry.execution.as_ref() == Some(&execution.id))
                .filter(|entry| entry.state == crate::state::QueueState::Queued)
            {
                return entry;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    })
    .await;
    assert!(restore.waits_for_update(), "{restore:?}");
    shoal_daemon::test_daemon::conflict_on_watched_pr(manager, &workspace.id).await;
    starting_restore(manager, execution.id.as_str()).await;
}

/// A terminate signal from outside Shoal to an idle agent alone, as a
/// terminal host's to its pane's foreground group, puts it to sleep.
#[tokio::test]
async fn an_idle_agent_a_signal_to_it_alone_ends_sleeps_until_an_update() {
    let (_root, manager, workspace, serving) = fixture().await;
    let (agent, execution) = idle_dying_agent(&manager, &workspace).await;
    signal_agent(&execution, Signal::TERM);
    assert_eq!(
        guard("the agent's exit", agent).await.unwrap().unwrap(),
        128 + Signal::TERM.as_raw()
    );
    sleeps_until_an_update(&manager, &workspace, &execution).await;
    serving.abort();
}

/// A terminate signal from outside Shoal to an idle agent and its wrapper
/// together, as a systemd scope's stop sends it, puts it to sleep.
#[tokio::test]
async fn an_idle_agent_a_signal_to_it_and_its_wrapper_ends_sleeps_until_an_update() {
    let (_root, manager, workspace, serving) = fixture().await;
    let (agent, execution) = idle_dying_agent(&manager, &workspace).await;
    let wrapper = execution.wrapper.as_ref().unwrap();
    let child = execution.child.as_ref().unwrap();
    crate::process::identity::signal(wrapper, Signal::TERM).unwrap();
    crate::process::identity::signal(child, Signal::TERM).unwrap();
    guard("the agent's exit", agent).await.unwrap().unwrap();
    sleeps_until_an_update(&manager, &workspace, &execution).await;
    serving.abort();
}

/// A terminate signal from outside Shoal to the wrapper of an idle agent
/// Shoal put to sleep leaves its restore to the agent queue, whose update
/// wakes it.
#[tokio::test]
async fn an_asleep_agent_a_signal_to_its_waiting_wrapper_ends_sleeps_until_an_update() {
    let (_root, manager, workspace, serving) = fixture().await;
    let (agent, execution) = idle_dying_agent(&manager, &workspace).await;
    let monitor = manager.gates.operation().await;
    assert!(
        manager
            .agents
            .stop_for_overload(
                &*manager,
                shoal_daemon::test_daemon::Pressure::Memory(
                    shoal_protocol::test_support::pressure::IN_USE
                )
            )
            .await
    );
    drop(monitor);
    wait_paused(&manager, &workspace).await;
    let wrapper = execution.wrapper.clone().unwrap();
    crate::process::identity::signal(&wrapper, Signal::TERM).unwrap();
    guard("the agent's exit", agent).await.unwrap().unwrap();
    sleeps_until_an_update(&manager, &workspace, &execution).await;
    serving.abort();
}

async fn launch_with_background(
    manager: &Manager,
    workspace: &crate::model::Workspace,
) -> (
    tokio::task::JoinHandle<Result<i32>>,
    crate::process::identity::Identity,
) {
    launch_agent_with_background(
        manager,
        workspace,
        "execution::tests::overload::tracked_agent_with_background_child",
    )
    .await
}

async fn launch_agent_with_background(
    manager: &Manager,
    workspace: &crate::model::Workspace,
    test: &str,
) -> (
    tokio::task::JoinHandle<Result<i32>>,
    crate::process::identity::Identity,
) {
    let launched = launch_child(manager, workspace, test);
    wait_launched(manager, workspace, "background", 1).await;
    wait_started(manager, workspace).await;
    let pid = fs::read_to_string(workspace.path.join("background")).unwrap();
    let background = crate::process::identity::capture(pid.parse().unwrap())
        .unwrap()
        .unwrap();
    (launched, background)
}

#[tokio::test]
async fn agent_exit_stops_commands_outside_the_agent_group() {
    let (_root, manager, workspace, serving) = fixture().await;
    let (launched, background) = launch_agent_with_background(
        &manager,
        &workspace,
        "execution::tests::overload::tracked_agent_exiting_with_background_child",
    )
    .await;
    fs::write(workspace.path.join("exit"), "").unwrap();
    // The wrapper exits only after the daemon acknowledges the exit.
    assert_eq!(
        guard("the launched agent's exit", launched)
            .await
            .unwrap()
            .unwrap(),
        0
    );
    assert!(!crate::process::identity::alive(&background).unwrap());
    assert!(
        manager
            .spaces
            .inspect_workspace(&*manager, &SpaceSelector::id(&workspace.id))
            .await
            .unwrap()
            .executions
            .is_empty()
    );
    serving.abort();
}

#[tokio::test]
async fn overload_stops_commands_outside_the_agent_group_and_restores_it() {
    let (_root, manager, workspace, serving) = fixture().await;
    let (launched, background) = launch_with_background(&manager, &workspace).await;
    assert!(
        manager
            .agents
            .stop_for_overload(
                &*manager,
                shoal_daemon::test_daemon::Pressure::Memory(
                    shoal_protocol::test_support::pressure::IN_USE
                )
            )
            .await
    );
    wait_paused(&manager, &workspace).await;
    assert!(!crate::process::identity::alive(&background).unwrap());
    publish_recovery(&manager);
    assert_eq!(
        guard("the launched agent's exit", launched)
            .await
            .unwrap()
            .unwrap(),
        0
    );
    assert_eq!(
        fs::read_to_string(workspace.path.join("restored")).unwrap(),
        "restored"
    );
    serving.abort();
}

#[tokio::test]
async fn overload_without_recovery_stops_commands_outside_the_agent_group() {
    let (_root, manager, workspace, serving) = fixture().await;
    set_recovery(&manager, false).await;
    let (launched, background) = launch_with_background(&manager, &workspace).await;
    assert!(
        manager
            .agents
            .stop_for_overload(
                &*manager,
                shoal_daemon::test_daemon::Pressure::Memory(
                    shoal_protocol::test_support::pressure::IN_USE
                )
            )
            .await
    );
    guard("the launched agent's exit", launched)
        .await
        .unwrap()
        .unwrap();
    assert!(!crate::process::identity::alive(&background).unwrap());
    // The execution ended proven, so `shoal resume` can select its record.
    assert!(
        manager
            .spaces
            .inspect_workspace(&*manager, &SpaceSelector::id(&workspace.id))
            .await
            .unwrap()
            .executions
            .is_empty()
    );
    assert!(manager.agents.saved_pending(&workspace.id).await);
    serving.abort();
}

#[tokio::test]
async fn cancelling_a_restore_still_stops_commands_outside_the_agent_group() {
    let (_root, manager, workspace, serving) = fixture().await;
    let (launched, background) = launch_with_background(&manager, &workspace).await;
    assert!(
        manager
            .agents
            .stop_for_overload(
                &*manager,
                shoal_daemon::test_daemon::Pressure::Memory(
                    shoal_protocol::test_support::pressure::IN_USE
                )
            )
            .await
    );
    // Disabling recovery cancels the restore however far the pause has come.
    set_recovery(&manager, false).await;
    guard("the launched agent's exit", launched)
        .await
        .unwrap()
        .unwrap();
    assert!(!crate::process::identity::alive(&background).unwrap());
    assert!(
        manager
            .spaces
            .inspect_workspace(&*manager, &SpaceSelector::id(&workspace.id))
            .await
            .unwrap()
            .executions
            .is_empty()
    );
    assert!(manager.agents.saved_pending(&workspace.id).await);
    serving.abort();
}

#[tokio::test]
async fn unproven_stop_keeps_the_agent_waiting_until_proof_then_restores_it() {
    let (_root, manager, workspace, serving) = fixture().await;
    let mut command = child_command(
        &manager,
        &workspace,
        "execution::tests::overload::tracked_agent_child",
    );
    let terminal = manager.paths.home.join("terminal");
    command.stderr(fs::File::create(&terminal).unwrap());
    let launched = run_child(command);
    wait_started(&manager, &workspace).await;
    // An incomplete launch identity stands in for survivors Shoal cannot stop.
    let group = manager
        .spaces
        .inspect_workspace(&*manager, &SpaceSelector::id(&workspace.id))
        .await
        .unwrap()
        .executions[0]
        .group_id;
    record_group(&manager, &workspace, None).await;
    assert!(
        manager
            .agents
            .stop_for_overload(
                &*manager,
                shoal_daemon::test_daemon::Pressure::Memory(
                    shoal_protocol::test_support::pressure::IN_USE
                )
            )
            .await
    );
    guard("the notification", async {
        while !manager
            .notifications
            .list(false, 10)
            .await
            .unwrap()
            .iter()
            .any(|event| event.kind == AlertKind::RecoveryBlocked)
        {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await;
    publish_recovery(&manager);
    assert!(!launched.is_finished());
    assert!(!workspace.path.join("restored").exists());
    record_group(&manager, &workspace, group).await;
    assert_eq!(
        guard("the launched agent's exit", launched)
            .await
            .unwrap()
            .unwrap(),
        0
    );
    assert_eq!(
        fs::read_to_string(workspace.path.join("restored")).unwrap(),
        "restored"
    );
    // The agent's terminal says what the restore waits for, as the user's notification does.
    let terminal = fs::read_to_string(&terminal).unwrap();
    assert!(
        terminal.contains("its launch identity is incomplete"),
        "{terminal}"
    );
    serving.abort();
}

#[tokio::test]
async fn manual_stop_cancels_waiting_recovery_and_leaves_a_restore_record() {
    let (_root, manager, workspace, serving) = fixture().await;
    let launched = launch(&manager, &workspace);
    wait_started(&manager, &workspace).await;
    assert!(
        manager
            .agents
            .stop_for_overload(
                &*manager,
                shoal_daemon::test_daemon::Pressure::Memory(
                    shoal_protocol::test_support::pressure::IN_USE
                )
            )
            .await
    );
    wait_paused(&manager, &workspace).await;
    wait_restore_queued(&manager).await;
    guard(
        "the space's stop",
        manager.agents.stop_space(
            &*manager,
            &SpaceSelector::id(&workspace.id),
            StopRequest::manual(),
        ),
    )
    .await
    .unwrap();
    guard("the launched agent's exit", launched)
        .await
        .unwrap()
        .unwrap();
    assert!(!workspace.path.join("restored").exists());
    assert!(queue_is_empty(&manager).await);
    let saved = manager.agents.saved(&workspace.id).await.unwrap();
    assert_eq!(saved.agents.len(), 1, "{saved:?}");
    // A manual stop never restores automatically.
    publish_recovery(&manager);
    assert!(!workspace.path.join("restored").exists());
    assert!(queue_is_empty(&manager).await);
    let record = manager
        .agents
        .saved_record(&saved.agents[0].id)
        .await
        .unwrap();
    // The wrapper that waited has exited, so resume restores the agent.
    let waiting = record.waiting.clone().unwrap();
    assert!(!crate::process::identity::alive(&waiting).unwrap());
    let saved = manager.agents.saved(&workspace.id).await.unwrap();
    assert!(saved.is_restorable(), "{saved:?}");
    assert_eq!(record.agent, "fixture");
    assert_eq!(
        record.cause,
        Some(shoal_protocol::agent_ends::EndCause::Pressure {
            load: shoal_protocol::agent_ends::Load::Memory,
            reading: Some(shoal_protocol::test_support::pressure::IN_USE),
        })
    );
    assert_eq!(
        record.stage,
        Some(shoal_core::execution::recovery::Stage::Stopped)
    );
    assert!(record.for_load);
    assert!(
        manager
            .spaces
            .cleanup_snapshot(&*manager, &workspace.id)
            .await
            .unwrap()
            .is_none()
    );
    serving.abort();
}

#[tokio::test]
async fn failed_restore_expansion_does_not_block_launch_or_manual_recovery_record() {
    let (_root, manager, workspace, serving) = fixture().await;
    let id = workspace.id.clone();
    manager
        .store
        .write(move |db| shoal_store::test_support::seeds::base_ref(db, &id, "refs/heads/missing"))
        .await
        .unwrap();
    fs::write(
        workspace.path.join(".shoal.toml"),
        "[agents.profiles.fixture]\nresume_command = ['./resume.sh', '{diff_base}']\n",
    )
    .unwrap();
    let launched = launch(&manager, &workspace);
    wait_started(&manager, &workspace).await;
    assert!(
        manager
            .agents
            .stop_for_overload(
                &*manager,
                shoal_daemon::test_daemon::Pressure::Memory(
                    shoal_protocol::test_support::pressure::IN_USE
                )
            )
            .await
    );
    guard("the launched agent's exit", launched)
        .await
        .unwrap()
        .unwrap();
    assert!(!workspace.path.join("restored").exists());
    assert!(manager.agents.saved_pending(&workspace.id).await);
    assert!(
        manager
            .spaces
            .inspect_workspace(&*manager, &SpaceSelector::id(&workspace.id))
            .await
            .unwrap()
            .executions
            .is_empty()
    );
    serving.abort();
}

#[tokio::test]
async fn refused_recovery_finishes_the_stopped_execution_and_retains_manual_recovery() {
    let (_root, manager, workspace, serving) = fixture().await;
    let launched = launch(&manager, &workspace);
    wait_started(&manager, &workspace).await;
    assert!(
        manager
            .agents
            .stop_for_overload(
                &*manager,
                shoal_daemon::test_daemon::Pressure::Memory(
                    shoal_protocol::test_support::pressure::IN_USE
                )
            )
            .await
    );
    wait_paused(&manager, &workspace).await;
    manager
        .spaces
        .set_state(&workspace.id, crate::state::WorkspaceState::Failed, None)
        .await
        .unwrap();
    let epoch = manager.agents.overload_recovery().epoch();
    manager.agents.overload_recovery().publish(Some(epoch));
    guard("the launched agent's exit", launched)
        .await
        .unwrap()
        .unwrap();
    assert!(
        manager
            .spaces
            .inspect_workspace(&*manager, &SpaceSelector::id(&workspace.id))
            .await
            .unwrap()
            .executions
            .is_empty()
    );
    assert!(!workspace.path.join("restored").exists());
    assert!(queue_is_empty(&manager).await);
    assert!(manager.agents.saved_pending(&workspace.id).await);
    // The agent's exit says why Shoal cancelled its restore, and what
    // restores it.
    let alerts = manager.notifications.list(false, 10).await.unwrap();
    let exit = (alerts.iter())
        .find(|alert| alert.kind == AlertKind::AgentExited)
        .unwrap();
    assert!(
        exit.message.contains("no longer ready for agent recovery")
            && exit.message.contains(&format!(
                "shoal resume {}",
                Selector::from(workspace.number)
            )),
        "{}",
        exit.message
    );
    serving.abort();
}

#[tokio::test]
async fn a_done_workspace_does_not_restore_its_stopped_agent() {
    let (_root, manager, workspace, serving) = fixture().await;
    let launched = launch(&manager, &workspace);
    wait_started(&manager, &workspace).await;
    manager
        .spaces
        .mark_space_done(
            &*manager,
            &SpaceSelector::id(&workspace.id),
            Done::default(),
            &Attacher::User,
        )
        .await
        .unwrap();
    assert!(
        manager
            .agents
            .stop_for_overload(
                &*manager,
                shoal_daemon::test_daemon::Pressure::Memory(
                    shoal_protocol::test_support::pressure::IN_USE
                )
            )
            .await
    );
    guard("the launched agent's exit", launched)
        .await
        .unwrap()
        .unwrap();
    assert!(!workspace.path.join("restored").exists());
    assert!(queue_is_empty(&manager).await);
    assert!(manager.agents.saved_pending(&workspace.id).await);
    serving.abort();
}

/// An agent that went back to work after `shoal done` and was stopped is
/// resumed by hand; the resume withdraws the completion, so the next stop
/// restores it.
#[tokio::test]
async fn resuming_a_done_workspaces_agent_lets_a_later_stop_restore_it() {
    let (_root, manager, workspace, serving) = fixture().await;
    let launched = launch(&manager, &workspace);
    wait_started(&manager, &workspace).await;
    let execution = only_execution(&manager, &workspace).await;
    manager
        .spaces
        .mark_space_done(
            &*manager,
            &SpaceSelector::id(&workspace.id),
            Done::default(),
            &Attacher::User,
        )
        .await
        .unwrap();
    assert!(
        manager
            .agents
            .stop_for_overload(
                &*manager,
                shoal_daemon::test_daemon::Pressure::Memory(
                    shoal_protocol::test_support::pressure::IN_USE
                )
            )
            .await
    );
    guard("the launched agent's exit", launched)
        .await
        .unwrap()
        .unwrap();
    fs::remove_file(workspace.path.join("started")).unwrap();
    let mut command = child_command(
        &manager,
        &workspace,
        "execution::tests::overload::resumed_agent_child",
    );
    command.env("SHOAL_TEST_RESTORES", execution.as_str());
    let resumed = run_child(command);
    wait_started(&manager, &workspace).await;
    wait_withdrawn(&manager, &workspace).await;
    assert!(
        manager
            .agents
            .stop_for_overload(
                &*manager,
                shoal_daemon::test_daemon::Pressure::Memory(
                    shoal_protocol::test_support::pressure::IN_USE
                )
            )
            .await
    );
    wait_paused(&manager, &workspace).await;
    publish_recovery(&manager);
    guard("the resume", resumed).await.unwrap().unwrap();
    assert_eq!(
        fs::read_to_string(workspace.path.join("restored")).unwrap(),
        "restored"
    );
    serving.abort();
}

/// The start of the restored agent withdraws the completion after its
/// process group is recorded.
async fn wait_withdrawn(manager: &Manager, workspace: &crate::model::Workspace) {
    guard("the completion", async {
        while manager
            .spaces
            .completion(&workspace.id)
            .await
            .unwrap()
            .is_some()
        {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    })
    .await;
}

/// Waits until the daemon handled the start of the workspace's running agent,
/// whose event it records last.
async fn wait_start_handled(manager: &Manager, workspace: &crate::model::Workspace) {
    use shoal_protocol::events::{EventItem, EventKind};
    let execution = only_execution(manager, workspace).await;
    guard("the space event", async {
        loop {
            let events = manager.space_events(None, 100).await.unwrap();
            if events.iter().any(|item| match item {
                EventItem::Event(event) => {
                    event.details.kind() == EventKind::AgentStarted
                        && (event.details.event.agent())
                            .and_then(|agent| agent.execution_id.as_ref().map(ExecutionId::as_str))
                            == Some(execution.as_str())
                }
                _ => false,
            }) {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    })
    .await;
}

async fn starting_restore(manager: &Manager, execution: &str) -> crate::model::QueueEntry {
    guard("the queue entry", async {
        loop {
            let entries = manager.agents.queue_entries(&*manager).await.unwrap();
            if let Some(entry) = entries.into_iter().find(|entry| {
                entry.execution.as_ref().map(ExecutionId::as_str) == Some(execution)
                    && entry.state == crate::state::QueueState::Starting
            }) {
                return entry;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    })
    .await
}

/// A restore Shoal queues on its own, such as one whose waiting wrapper
/// failed to start the agent, keeps the completion when the new wrapper the
/// agent queue starts restores the agent.
#[tokio::test]
async fn an_automatic_restore_in_a_new_wrapper_keeps_the_completion() {
    let (_root, manager, workspace, serving) = fixture().await;
    let launched = launch(&manager, &workspace);
    wait_started(&manager, &workspace).await;
    let execution = only_execution(&manager, &workspace).await;
    manager
        .spaces
        .mark_space_done(
            &*manager,
            &SpaceSelector::id(&workspace.id),
            Done::default(),
            &Attacher::User,
        )
        .await
        .unwrap();
    assert!(
        manager
            .agents
            .stop_for_overload(
                &*manager,
                shoal_daemon::test_daemon::Pressure::Memory(
                    shoal_protocol::test_support::pressure::IN_USE
                )
            )
            .await
    );
    guard("the launched agent's exit", launched)
        .await
        .unwrap()
        .unwrap();
    fs::remove_file(workspace.path.join("started")).unwrap();
    let space = Space::from(workspace.clone());
    (manager.agents)
        .requeue_failed_restore_for_test(&*manager, &space, &"fixture".into(), &execution)
        .await
        .unwrap();
    let restore = starting_restore(&manager, execution.as_str()).await;
    let mut command = child_command(
        &manager,
        &workspace,
        "execution::tests::overload::resumed_agent_child",
    );
    command
        .env("SHOAL_TEST_RESTORES", execution.as_str())
        .env("SHOAL_TEST_QUEUE_ENTRY", &restore.id);
    let restored = run_child(command);
    wait_started(&manager, &workspace).await;
    wait_start_handled(&manager, &workspace).await;
    assert!(
        manager
            .spaces
            .completion(&workspace.id)
            .await
            .unwrap()
            .is_some()
    );
    guard(
        "the space's stop",
        manager.agents.stop_space(
            &*manager,
            &SpaceSelector::id(&workspace.id),
            StopRequest::manual(),
        ),
    )
    .await
    .unwrap();
    guard("the restore", restored).await.unwrap().unwrap();
    serving.abort();
}

async fn only_execution(manager: &Manager, workspace: &crate::model::Workspace) -> ExecutionId {
    let mut executions = manager
        .spaces
        .inspect_workspace(manager, &SpaceSelector::id(&workspace.id))
        .await
        .unwrap()
        .executions;
    assert_eq!(executions.len(), 1);
    executions.remove(0).id
}

/// The agent execution `SHOAL_TEST_RESTORES` saved, restored in a new wrapper as
/// `shoal resume` restores it, taking over the queue entry
/// `SHOAL_TEST_QUEUE_ENTRY` names, if any, as a restart's new wrapper does.
#[tokio::test]
#[ignore = "isolated restoring wrapper launched by overload tests"]
async fn resumed_agent_child() {
    if std::env::var_os("SHOAL_TEST_HELPER").is_none() {
        return;
    }
    let entry = std::env::var("SHOAL_TEST_QUEUE_ENTRY").ok();
    let wrapper = super::Wrapper::here(entry.map(QueueEntryId::from));
    let id = SpaceSelector::Id(std::env::var("SHOAL_TEST_WORKSPACE").unwrap().into());
    let restores = std::env::var("SHOAL_TEST_RESTORES").unwrap();
    let script = "trap 'exit 0' TERM; touch started; while :; do sleep 1; done";
    let code = crate::execution::run_recovery(
        wrapper.caller(),
        id,
        vec!["sh".into(), "-c".into(), script.into()],
        shoal_protocol::executions::TrackedAgent::named("fixture"),
        (vec![restores.into()], None),
    )
    .await
    .unwrap_or_else(|error| {
        eprintln!("shoal: {error:#}");
        1
    });
    std::process::exit(code);
}

#[tokio::test]
async fn finishing_the_assignment_cancels_a_waiting_restore() {
    let (_root, manager, workspace, serving) = fixture().await;
    let launched = launch(&manager, &workspace);
    wait_started(&manager, &workspace).await;
    assert!(
        manager
            .agents
            .stop_for_overload(
                &*manager,
                shoal_daemon::test_daemon::Pressure::Memory(
                    shoal_protocol::test_support::pressure::IN_USE
                )
            )
            .await
    );
    wait_paused(&manager, &workspace).await;
    wait_restore_queued(&manager).await;
    manager
        .spaces
        .mark_space_done(
            &*manager,
            &SpaceSelector::id(&workspace.id),
            Done::default(),
            &Attacher::User,
        )
        .await
        .unwrap();
    publish_recovery(&manager);
    guard("the launched agent's exit", launched)
        .await
        .unwrap()
        .unwrap();
    assert!(!workspace.path.join("restored").exists());
    assert!(queue_is_empty(&manager).await);
    assert!(manager.agents.saved_pending(&workspace.id).await);
    serving.abort();
}

async fn set_recovery(manager: &Manager, enabled: bool) {
    configure_fixture(
        manager,
        &format!("[machine.overload.recovery]\nenabled = {enabled}\n"),
    )
    .await;
}

fn publish_recovery(manager: &Manager) {
    let epoch = manager.agents.overload_recovery().epoch();
    manager.agents.overload_recovery().publish(Some(epoch));
}

#[tokio::test]
async fn disabling_recovery_while_an_agent_waits_finishes_it_with_a_restore_record() {
    let (_root, manager, workspace, serving) = fixture().await;
    let launched = launch(&manager, &workspace);
    wait_started(&manager, &workspace).await;
    assert!(
        manager
            .agents
            .stop_for_overload(
                &*manager,
                shoal_daemon::test_daemon::Pressure::Memory(
                    shoal_protocol::test_support::pressure::IN_USE
                )
            )
            .await
    );
    wait_paused(&manager, &workspace).await;
    // Load never recovers here: disabling alone must end the wait.
    set_recovery(&manager, false).await;
    guard("the launched agent's exit", launched)
        .await
        .unwrap()
        .unwrap();
    assert!(!workspace.path.join("restored").exists());
    assert!(manager.agents.saved_pending(&workspace.id).await);
    serving.abort();
}

#[tokio::test]
async fn enabling_recovery_applies_to_an_agent_started_without_it() {
    let (_root, manager, workspace, serving) = fixture().await;
    set_recovery(&manager, false).await;
    let launched = launch(&manager, &workspace);
    wait_started(&manager, &workspace).await;
    set_recovery(&manager, true).await;
    assert!(
        manager
            .agents
            .stop_for_overload(
                &*manager,
                shoal_daemon::test_daemon::Pressure::Memory(
                    shoal_protocol::test_support::pressure::IN_USE
                )
            )
            .await
    );
    wait_paused(&manager, &workspace).await;
    publish_recovery(&manager);
    guard("the launched agent's exit", launched)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        fs::read_to_string(workspace.path.join("restored")).unwrap(),
        "restored"
    );
    serving.abort();
}

#[tokio::test]
async fn recovery_disconnect_closes_the_connection_without_forgetting_ownership() {
    let (_root, manager, workspace, serving) = fixture().await;
    let launched = launch(&manager, &workspace);
    wait_started(&manager, &workspace).await;
    assert!(
        manager
            .agents
            .stop_for_overload(
                &*manager,
                shoal_daemon::test_daemon::Pressure::Memory(
                    shoal_protocol::test_support::pressure::IN_USE
                )
            )
            .await
    );
    wait_paused(&manager, &workspace).await;
    wait_restore_queued(&manager).await;
    launched.abort();
    guard("the inspection", async {
        loop {
            let inspection = manager
                .spaces
                .inspect_workspace(&*manager, &SpaceSelector::id(&workspace.id))
                .await
                .unwrap();
            if inspection
                .executions
                .iter()
                .any(|execution| execution.state == crate::state::ExecutionState::Unknown)
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await;
    assert!(!workspace.path.join("restored").exists());
    // The restore keeps its place while the wrapper may reattach.
    assert!(!queue_is_empty(&manager).await);
    // A restart stops the daemon first: its dispatcher would otherwise
    // write to the store the reopened daemon loaded.
    serving.abort();
    let _ = serving.await;
    manager.store.shutdown().await;
    let reopened = Manager::open(
        manager.paths.clone(),
        Default::default(),
        shoal_daemon::test_daemon::Workers::Fake,
    )
    .await
    .unwrap();
    assert!(
        !reopened
            .agents
            .stop_for_overload(
                &*reopened,
                shoal_daemon::test_daemon::Pressure::Memory(
                    shoal_protocol::test_support::pressure::IN_USE
                )
            )
            .await
    );
    assert!(
        !reopened
            .spaces
            .inspect_workspace(&*reopened, &SpaceSelector::id(&workspace.id))
            .await
            .unwrap()
            .executions
            .is_empty()
    );
    reopened.store.shutdown().await;
}

#[tokio::test]
async fn critical_disk_space_stops_commands_and_restores_agents_once_space_recovers() {
    let (_root, manager, workspace, serving) = fixture().await;
    configure_disk_fixture(&manager, "[cleanup]\ngrace_minutes = 0").await;
    let agent = launch(&manager, &workspace);
    let command = launch_child(
        &manager,
        &workspace,
        "execution::tests::overload::tracked_command_child",
    );
    wait_started(&manager, &workspace).await;
    wait_launched(&manager, &workspace, "command-started", 2).await;
    let mut monitor = shoal_daemon::test_daemon::DiskMonitor::default();
    let now = tokio::time::Instant::now();
    let empty = |_: &std::path::Path| Ok(0);
    guard("the overload check", monitor.check(&manager, now, empty))
        .await
        .unwrap();
    guard("the command's exit", command).await.unwrap().unwrap();
    wait_paused(&manager, &workspace).await;
    let saved = manager.agents.saved(&workspace.id).await.unwrap();
    assert_eq!(saved.agents.len(), 1, "{saved:?}");
    let record = manager
        .agents
        .saved_record(&saved.agents[0].id)
        .await
        .unwrap();
    let reason = record.cause.unwrap().to_string();
    assert!(reason.contains("0.0 GiB free"), "{reason}");
    let messages = manager
        .notifications
        .list(false, 10)
        .await
        .unwrap()
        .into_iter()
        .filter(|event| event.kind == AlertKind::AgentStopped)
        .map(|event| event.message)
        .collect::<Vec<_>>();
    assert_eq!(messages.len(), 2, "{messages:?}");
    // Later critical readings leave the waiting agent's restore in place.
    guard("the overload check", monitor.check(&manager, now, empty))
        .await
        .unwrap();
    assert!(!manager.config_state.disk_space_recovered());
    guard(
        "the overload check",
        monitor.check(&manager, now, |_: &std::path::Path| Ok(u64::MAX)),
    )
    .await
    .unwrap();
    assert!(manager.config_state.disk_space_recovered());
    publish_recovery(&manager);
    assert_eq!(guard("the agent's exit", agent).await.unwrap().unwrap(), 0);
    assert_eq!(
        fs::read_to_string(workspace.path.join("restored")).unwrap(),
        "restored"
    );
    serving.abort();
}

#[tokio::test]
async fn terminal_wrappers_allow_resets_before_and_after_the_agent_stops() -> Result<()> {
    use shoal_daemon::test_daemon::overload::{output, seeded_fixture};
    let (_root, manager, workspace, serving) = seeded_fixture().await;
    configure_disk_fixture(&manager, "[cleanup]\ngrace_minutes = 0").await;
    let extra = output(&workspace, 1);
    let mut command = child_command(
        &manager,
        &workspace,
        "execution::tests::overload::tracked_agent_child",
    );
    command.current_dir(&workspace.path);
    let agent = run_child(command);
    wait_started(&manager, &workspace).await;
    let mut monitor = shoal_daemon::test_daemon::DiskMonitor::default();
    let now = tokio::time::Instant::now();
    let available = |_: &std::path::Path| Ok(if extra.exists() { 0 } else { u64::MAX });
    guard(
        "the overload check",
        monitor.check(&manager, now, available),
    )
    .await?;
    wait_paused(&manager, &workspace).await;
    let saved = manager.agents.saved(&workspace.id).await?;
    idle_cleanup::wait_restore_waits(&manager, saved.agents[0].id.as_str()).await;
    assert!(!extra.exists(), "{}", extra.display());
    output(&workspace, 1);
    guard(
        "the overload check",
        monitor.check(&manager, now + Duration::from_secs(30), available),
    )
    .await?;
    assert!(!extra.exists());
    assert!(workspace.path.join("out/seed").is_dir());
    assert!(!manager.config_state.disk_space_recovered());
    guard(
        "the overload check",
        monitor.check(&manager, now + Duration::from_secs(31), available),
    )
    .await?;
    assert!(manager.config_state.disk_space_recovered());
    publish_recovery(&manager);
    assert_eq!(guard("the agent's exit", agent).await??, 0);
    assert!(workspace.path.join("restored").is_file());
    serving.abort();
    Ok(())
}

static WORKER: crate::config::modes::ModeName = crate::config::modes::ModeName::DEFAULT;

fn restored<'a>(
    agent: &str,
    session: Option<&'a shoal_ids::agent_session_ids::AgentSessionId>,
) -> crate::execution::Restored<'a> {
    let agent = Box::leak(Box::new(agent.into()));
    static OWN: crate::agent::ModelChoice = crate::agent::ModelChoice {
        model: None,
        effort: None,
    };
    crate::execution::Restored {
        mode: &WORKER,
        narrowing: Default::default(),
        agent,
        model: &OWN,
        session,
    }
}

/// Load never stops a light agent; the same agent in a heavy mode stops.
#[tokio::test]
async fn load_never_stops_a_light_agent() {
    let (_root, manager, workspace, serving) = fixture().await;
    let settings = "[cleanup]\ngrace_minutes = 0";
    configure_fixture(
        &manager,
        &format!("{settings}\n[modes.worker]\nweight = 'light'"),
    )
    .await;
    let launched = launch(&manager, &workspace);
    wait_started(&manager, &workspace).await;
    assert!(
        !manager
            .agents
            .stop_for_overload(
                &*manager,
                shoal_daemon::test_daemon::Pressure::Memory(
                    shoal_protocol::test_support::pressure::IN_USE
                )
            )
            .await
    );
    configure_fixture(&manager, settings).await;
    assert!(
        manager
            .agents
            .stop_for_overload(
                &*manager,
                shoal_daemon::test_daemon::Pressure::Memory(
                    shoal_protocol::test_support::pressure::IN_USE
                )
            )
            .await
    );
    wait_paused(&manager, &workspace).await;
    wait_restore_queued(&manager).await;
    let epoch = manager.agents.overload_recovery().epoch();
    manager.agents.overload_recovery().publish(Some(epoch));
    assert_eq!(
        guard("the launched agent's exit", launched)
            .await
            .unwrap()
            .unwrap(),
        0
    );
    serving.abort();
}

/// Wait until a daemon update could quiesce operations, letting them run
/// again at once.
async fn update_gets_through(manager: &Manager) {
    guard("the gates' quiescence", async {
        while manager.gates.try_quiesce().is_none() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await;
}
