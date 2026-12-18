use super::*;
use shoal_core::test_support::install_test_script;

/// A fake `rex` that records its arguments and answers from `answers`, a
/// Python dict from the first arguments to (exit status, stdout).
fn fake(answers: &str) -> (tempfile::TempDir, Rex) {
    let root = tempfile::tempdir().unwrap();
    let program = root.path().join("rex");
    install_test_script(
        &program,
        format!(
            r#"#!/usr/bin/env python3
import json, sys
args = sys.argv[1:]
with open(sys.argv[0] + '.calls', 'a') as calls:
    calls.write(json.dumps(args) + '\n')
answers = {answers}
words = [arg for arg in args if not arg.startswith('--autostart') and arg not in ('--server', 'unix:///rex.sock')]
for prefix, (status, out) in answers.items():
    if tuple(words[:len(prefix)]) == prefix:
        print(out)
        sys.exit(status)
sys.exit(9)
"#
        ),
    );
    let rex = Rex {
        program,
        server: Some("unix:///rex.sock".into()),
    };
    (root, rex)
}

fn calls(root: &tempfile::TempDir) -> Vec<Vec<String>> {
    std::fs::read_to_string(root.path().join("rex.calls"))
        .unwrap_or_default()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

#[test]
fn the_oldest_session_with_the_label_is_reused() {
    let sessions: Sessions = serde_json::from_str(
        r#"{"sessions":[{"session_id":"session:02","label":"shoal"},{"session_id":"session:01","label":"shoal"},{"session_id":"session:00","label":"other"},{"session_id":"session:03"}]}"#,
    )
    .unwrap();
    assert_eq!(
        oldest_labelled(&sessions.sessions, "shoal"),
        Some("session:01")
    );
    assert_eq!(oldest_labelled(&sessions.sessions, "none"), None);
}

#[test]
fn only_the_shell_rex_started_in_the_foreground_is_at_its_prompt() {
    let idle: Processes = serde_json::from_str(
        r#"{"last_exit":null,"child":{"pid":2057,"name":"login"},"foreground":{"pid":3049,"name":"zsh"},"ancestors":[{"pid":2057,"name":"login"}]}"#,
    )
    .unwrap();
    assert!(idle.shell_in_foreground());
    let busy: Processes = serde_json::from_str(
        r#"{"last_exit":null,"child":{"pid":2057},"foreground":{"pid":10160,"name":"sleep"},"ancestors":[{"pid":3049},{"pid":2057}]}"#,
    )
    .unwrap();
    assert!(!busy.shell_in_foreground());
    // A shell that ran `exec vim` keeps its process, now the editor's.
    let replaced: Processes = serde_json::from_str(
        r#"{"last_exit":null,"child":{"pid":2057,"name":"login"},"foreground":{"pid":3049,"name":"vim"},"ancestors":[{"pid":2057,"name":"login"}]}"#,
    )
    .unwrap();
    assert!(!replaced.shell_in_foreground());
    let exited: Processes = serde_json::from_str(
        r#"{"last_exit":{"code":0},"child":{"pid":2057},"foreground":{"pid":2057},"ancestors":[]}"#,
    )
    .unwrap();
    assert!(!exited.shell_in_foreground());
}

#[test]
fn only_a_connected_mac_app_shows_selections() {
    let clients: Clients = serde_json::from_str(
        r#"{"clients":[{"client_id":"client:cli","info":{"kind":"cli","platform":"macos"},"connection_state":"connected"},{"client_id":"client:phone","info":{"kind":"app","platform":"ios"},"connection_state":"connected"},{"client_id":"client:gone","info":{"kind":"app","platform":"macos"},"connection_state":"disconnected"},{"client_id":"client:mac","info":{"kind":"app","platform":"macos"},"connection_state":"connected"}]}"#,
    )
    .unwrap();
    assert_eq!(clients.mac_app(), Some("client:mac"));
    let none: Clients = serde_json::from_str(r#"{"clients":[]}"#).unwrap();
    assert_eq!(none.mac_app(), None);
}

#[tokio::test]
async fn an_app_on_another_machine_is_found_by_the_label_it_reports() {
    let (root, rex) = fake(
        r#"{('client', 'ls'): (0, '{"clients":[{"client_id":"client:gone","info":{"kind":"app","platform":"macos","label":"desk"},"connection_state":"disconnected"},{"client_id":"client:cli","info":{"kind":"cli","label":"desk"},"connection_state":"connected"},{"client_id":"client:desk","info":{"kind":"app","platform":"macos","label":"desk"},"connection_state":"connected"},{"client_id":"client:here","info":{"kind":"app","platform":"macos","label":"mini"},"connection_state":"connected"}]}'), ('-C',): (0, '')}"#,
    );
    let block = Block {
        session: "session:a".into(),
        window: Some("window:b".into()),
    };
    assert!(rex.show_in_app_labelled("desk", &block).await.unwrap());
    let selected = calls(&root)
        .into_iter()
        .find(|call| call.contains(&"-C".into()));
    let selected = selected.unwrap();
    assert!(selected.contains(&"client:desk".into()), "{selected:?}");
    assert!(!rex.show_in_app_labelled("laptop", &block).await.unwrap());
}

#[tokio::test]
async fn this_machine_s_app_reports_its_label_and_the_server_its_address() {
    let (_root, rex) = fake(
        r#"{('client', 'ls'): (0, '{"clients":[{"client_id":"client:phone","info":{"kind":"app","platform":"ios","label":"phone"},"connection_state":"connected"},{"client_id":"client:mac","info":{"kind":"app","platform":"macos","label":"mini"},"connection_state":"connected"}]}'), ('whoami',): (0, '{"tailscale":{"state":"running","dns_name":"mini-rex.tail.ts.net"}}')}"#,
    );
    assert_eq!(rex.mac_app_label().await.unwrap().as_deref(), Some("mini"));
    assert_eq!(
        rex.address().await.unwrap().as_deref(),
        Some("mini-rex.tail.ts.net")
    );
    let (_root, alone) = fake(r#"{('whoami',): (0, '{"account":"me"}')}"#);
    assert_eq!(alone.address().await.unwrap(), None);
}

#[test]
fn connected_apps_with_a_session_open_show_it() {
    let clients: Clients = serde_json::from_str(
        r#"{"clients":[{"client_id":"client:cli","info":{"kind":"cli"},"connection_state":"connected","session_ids":["session:a"]},{"client_id":"client:phone","info":{"kind":"app","platform":"ios"},"connection_state":"connected","session_ids":["session:a","session:b"]},{"client_id":"client:gone","info":{"kind":"app"},"connection_state":"disconnected","session_ids":["session:a"]},{"client_id":"client:mac","info":{"kind":"app","platform":"macos"},"connection_state":"connected"}]}"#,
    )
    .unwrap();
    assert_eq!(clients.showing("session:a"), 1);
    assert_eq!(clients.showing("session:b"), 1);
    assert_eq!(clients.showing("session:c"), 0);
}

#[test]
fn origins_record_how_to_reach_the_server_again() {
    let (_root, rex) = fake("{}");
    let recorded = Rex::recorded(&rex.data()).unwrap();
    assert_eq!(recorded, rex);
}

#[tokio::test]
async fn older_api_revisions_are_refused_by_name() {
    let (_root, old) =
        fake(r#"{('version',): (0, '{"rex_version": "0.0.1", "api_revision": 18}')}"#);
    let error = old.ensure_supported().await.unwrap_err().to_string();
    assert!(
        error.contains("revision 18") && error.contains("revision 19"),
        "{error}"
    );
    let (_root, current) =
        fake(r#"{('version',): (0, '{"rex_version": "0.0.2", "api_revision": 19}')}"#);
    current.ensure_supported().await.unwrap();
}

#[tokio::test]
async fn a_missing_session_is_created_and_an_existing_one_reused() {
    let (root, rex) = fake(
        r#"{('ls',): (0, '{"sessions": []}'), ('session', 'new'): (0, '{"session_id": "session:new"}')}"#,
    );
    let cwd = Path::new("/repo");
    assert_eq!(rex.session("shoal", cwd).await.unwrap(), "session:new");
    assert!(calls(&root).iter().any(|call| call.ends_with(&[
        "session".into(),
        "new".into(),
        "shoal".into(),
        "-c".into(),
        "/repo".into(),
        "--json".into()
    ])));
    let (root, rex) = fake(
        r#"{('ls',): (0, '{"sessions": [{"session_id": "session:old", "label": "shoal"}]}')}"#,
    );
    assert_eq!(rex.session("shoal", cwd).await.unwrap(), "session:old");
    assert_eq!(calls(&root).len(), 1);
}

#[tokio::test]
async fn a_gone_block_reads_as_gone_and_is_already_closed() {
    let (root, rex) = fake(r#"{('block', 'inspect'): (3, 'not found')}"#);
    assert_eq!(rex.block("block:1").await.unwrap(), None);
    rex.close("block:1").await.unwrap();
    let calls = calls(&root);
    assert!(
        calls.iter().all(|call| !call.contains(&"close".to_owned())),
        "{calls:?}"
    );
}

#[tokio::test]
async fn an_unreachable_server_is_an_error_not_a_gone_block() {
    let (_root, rex) = fake(r#"{('block', 'inspect'): (4, 'no Rex server is running')}"#);
    assert!(rex.block("block:1").await.is_err());
}

#[tokio::test(start_paused = true)]
async fn a_rex_that_never_ends_fails_the_call_naming_it() {
    let root = tempfile::tempdir().unwrap();
    let program = root.path().join("rex");
    install_test_script(&program, "#!/bin/sh\nexec sleep 600\n");
    let rex = Rex {
        program,
        server: None,
    };
    let error = format!("{:#}", rex.block("block:1").await.unwrap_err());
    assert!(error.contains("block inspect block:1"), "{error}");
}

#[tokio::test]
async fn a_new_window_runs_its_command() {
    let (root, rex) = fake(
        r#"{('api', 'call', 'session.new_window'): (0, '{"window_id": "window:1", "block_ids": ["block:1"], "revision": 2}')}"#,
    );
    let opened = rex
        .open(&Shell {
            session: "session:1",
            label: "shoal#1",
            cwd: Path::new("/work"),
            focus: false,
            command: Some(&["shoal".into(), "internal".into()]),
            beside: None,
        })
        .await
        .unwrap();
    assert_eq!(
        opened,
        Opened {
            window: Some("window:1".into()),
            block: "block:1".into()
        }
    );
    let call = calls(&root).pop().unwrap();
    let input: serde_json::Value = serde_json::from_str(call.last().unwrap()).unwrap();
    assert_eq!(input["focus"], false);
    assert_eq!(input["window_label"], "shoal#1");
    assert_eq!(input["layout"]["block"]["label"], "shoal#1");
    let options = &input["layout"]["block"]["options"];
    assert_eq!(options["cwd"], "/work");
    assert_eq!(options["command"], serde_json::json!(["shoal", "internal"]));
}

/// A `window ls` answer: window:1 holds block:1 alone, window:2 holds
/// block:2 beside the user's block:3 in a floating layer.
const WINDOWS: &str = r#"{"windows": [{"window_id": "window:1", "label": "alone", "layers": [{"blocks": [{"block_id": "block:1", "label": "shell"}]}]}, {"window_id": "window:2", "label": "mine", "layers": [{"blocks": [{"block_id": "block:2", "label": "beside"}]}, {"blocks": [{"block_id": "block:3", "label": "shell"}]}]}]}"#;

fn at(window: &str) -> Block {
    Block {
        session: "session:1".into(),
        window: Some(window.into()),
    }
}

#[test]
fn a_block_alone_in_its_window_goes_by_the_windows_name_and_others_by_their_own() {
    let windows: Windows = serde_json::from_str(WINDOWS).unwrap();
    let [alone, shared] = &windows.windows[..] else {
        panic!("two windows");
    };
    assert_eq!(alone.name_of("block:1").as_deref(), Some("alone"));
    assert_eq!(shared.name_of("block:2").as_deref(), Some("beside"));
    assert_eq!(shared.name_of("block:9"), None);
}

#[tokio::test]
async fn renaming_a_block_beside_others_leaves_their_window_alone() {
    let answers = format!(
        "{{('window', 'ls'): (0, '{WINDOWS}'), ('api', 'call'): (0, '{{\"revision\": 3}}')}}"
    );
    let renames = |root: &tempfile::TempDir| -> Vec<serde_json::Value> {
        calls(root)
            .into_iter()
            .filter(|call| call.contains(&"call".to_owned()))
            .map(|call| {
                let mut input: serde_json::Value =
                    serde_json::from_str(call.last().unwrap()).unwrap();
                input["method"] = call[call.len() - 2].clone().into();
                input
            })
            .collect()
    };
    let (root, rex) = fake(&answers);
    rex.rename("block:2", &at("window:2"), "placed")
        .await
        .unwrap();
    let renamed = renames(&root);
    assert_eq!(renamed.len(), 1, "{renamed:?}");
    assert_eq!(renamed[0]["method"], "session.set_block_label");
    assert_eq!(renamed[0]["block_id"], "block:2");
    assert_eq!(renamed[0]["label"], "placed");
    let (root, rex) = fake(&answers);
    rex.rename("block:1", &at("window:1"), "placed")
        .await
        .unwrap();
    let renamed = renames(&root);
    assert_eq!(renamed.len(), 2, "{renamed:?}");
    assert_eq!(renamed[1]["method"], "session.set_window_label");
    assert_eq!(renamed[1]["window_id"], "window:1");
    assert_eq!(renamed[1]["label"], "placed");
}

#[tokio::test]
async fn a_split_runs_its_command_beside_its_anchor() {
    let (root, rex) = fake(
        r#"{('api', 'call', 'session.new_split'): (0, '{"anchor_id": "block:1", "block_ids": ["block:2"], "split_ids": ["split:1"], "revision": 3}')}"#,
    );
    let opened = rex
        .open(&Shell {
            session: "session:1",
            label: "shoal#1",
            cwd: Path::new("/work"),
            focus: true,
            command: Some(&["shoal".into(), "internal".into()]),
            beside: Some("block:1"),
        })
        .await
        .unwrap();
    assert_eq!(
        opened,
        Opened {
            window: None,
            block: "block:2".into()
        }
    );
    let call = calls(&root).pop().unwrap();
    let input: serde_json::Value = serde_json::from_str(call.last().unwrap()).unwrap();
    assert_eq!(input["anchor_id"], "block:1");
    assert_eq!(
        (&input["direction"], &input["side"]),
        (&"horizontal".into(), &"after".into())
    );
    assert_eq!(input["focus"], true);
    assert!(input.get("window_label").is_none());
    let block = &input["layout"]["block"];
    assert_eq!(block["label"], "shoal#1");
    assert_eq!(
        block["options"]["command"],
        serde_json::json!(["shoal", "internal"])
    );
}

#[tokio::test]
async fn an_unreachable_server_shows_no_prompt_to_rerun_at() {
    let (_root, rex) = fake(r#"{('block', 'call'): (4, 'no Rex server is running')}"#);
    assert!(!rex.at_prompt("block:1").await);
}

#[tokio::test]
async fn closing_a_block_leaves_its_window_to_rex() {
    let (root, rex) = fake(
        r#"{('block', 'inspect'): (0, '{"session_id": "session:1", "block": {"window_id": "window:1"}}'), ('block', 'close'): (0, '')}"#,
    );
    // The fake still reports the block after closing, as a refused close would.
    assert!(rex.close("block:1").await.is_err());
    let closes: Vec<_> = calls(&root)
        .into_iter()
        .filter(|call| call.contains(&"close".to_owned()))
        .collect();
    assert_eq!(closes.len(), 1);
    assert!(closes[0].contains(&"block".to_owned()), "{:?}", closes[0]);
}

#[tokio::test]
async fn a_blocks_input_mode_tells_whether_its_line_editor_runs() {
    let (_root, rex) = fake(
        r#"{('block', 'call', '-b', 'block:1', 'input_mode'): (0, '{"echo": false, "canonical": false, "signals": true}'), ('block', 'call', '-b', 'block:2', 'input_mode'): (0, '{"echo": true, "canonical": true, "signals": true}')}"#,
    );
    assert_eq!(rex.canonical("block:1").await, Some(false));
    assert_eq!(rex.canonical("block:2").await, Some(true));
    assert_eq!(rex.canonical("block:3").await, None);
}

#[tokio::test]
async fn configured_sessions_follow_ids_and_never_adopt_a_manual_namesake() -> Result<()> {
    let (root, rex) = fake(
        r#"{
        ('ls',): (0, '{"sessions":[{"session_id":"session:manual","label":"repo"},{"session_id":"session:ours","label":"renamed"}]}'),
        ('api','call','session.create'): (0, '{"session_id":"session:ours"}')
    }"#,
    );
    let association = root.path().join("repo.id");
    std::fs::write(&association, "session:gone")?;
    let created = rex.managed_session("repo", &association).await?;
    assert_eq!(created, "session:ours");
    assert_eq!(std::fs::read_to_string(&association)?, created);
    assert_eq!(rex.managed_session("repo", &association).await?, created);
    let creates: Vec<_> = calls(&root)
        .into_iter()
        .filter(|args| args.iter().any(|arg| arg == "session.create"))
        .collect();
    assert_eq!(creates.len(), 1, "{creates:?}");
    assert_eq!(creates[0].last().unwrap(), r#"{"label":"repo"}"#);
    Ok(())
}

#[test]
fn a_dedicated_server_never_substitutes_a_personal_binary() {
    let env = Environment::default().with([
        ("REX_SERVER", "unix:///state/rex/control"),
        ("REX_BIN_DIR", "/personal"),
    ]);
    assert!(Rex::here(&env).is_err());
    let binary = Path::new("/state/rex/releases/pinned").join(crate::managed_rex::PROGRAM);
    let env = env.with([("REX_BIN_DIR", binary.parent().unwrap())]);
    let server = Rex::here(&env).unwrap();
    assert_eq!(server.program, binary);
    assert_eq!(Rex::recorded(&server.data()).unwrap(), server);
    assert_eq!(
        Rex::managed_state(&server.data()),
        Some(Path::new("/state"))
    );
}

#[test]
fn a_dedicated_binary_is_found_through_a_symlinked_state_directory() {
    let root = tempfile::tempdir().unwrap();
    let state = root.path().join("state");
    let releases = state.join("rex/releases/pinned");
    std::fs::create_dir_all(&releases).unwrap();
    let linked = root.path().join("linked");
    std::os::unix::fs::symlink(&state, &linked).unwrap();
    let binary = releases.join(crate::managed_rex::PROGRAM);
    let socket = linked.join("rex/control");
    let env = Environment::default().with([
        ("REX_SERVER", socket.as_os_str()),
        ("REX_BIN_DIR", binary.parent().unwrap().as_os_str()),
    ]);
    let server = Rex::here(&env).unwrap();
    assert_eq!(server.program, binary);
    let outside = root.path().join("outside/rex/releases/pinned");
    std::fs::create_dir_all(&outside).unwrap();
    let binary = outside.join(crate::managed_rex::PROGRAM);
    let env = env.with([("REX_BIN_DIR", binary.parent().unwrap().as_os_str())]);
    assert!(Rex::here(&env).is_err());
}
