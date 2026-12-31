use std::collections::BTreeMap;

use super::*;
use crate::agents::tests::{WITH_WORKTREE, WITHOUT_WORKTREE};

#[test]
fn an_agent_without_a_worktree_runs_every_hook_but_the_subagent_brief() {
    let mut chat = Codex.hook_args(WITHOUT_WORKTREE, false).unwrap();
    let mut workspace = Codex.hook_args(WITH_WORKTREE, false).unwrap();
    let starts = |args: &[OsString]| {
        (args.iter())
            .position(|arg| arg.to_str().unwrap().starts_with("hooks.SubagentStart="))
            .unwrap()
    };
    let (in_chat, in_workspace) = (starts(&chat), starts(&workspace));
    let (chat_starts, workspace_starts) = (
        chat.remove(in_chat).into_string().unwrap(),
        workspace.remove(in_workspace).into_string().unwrap(),
    );
    assert!(
        chat_starts.contains("internal subagent --integration codex"),
        "{chat_starts}"
    );
    assert!(!chat_starts.contains("subagent-start"), "{chat_starts}");
    assert!(
        workspace_starts.contains("subagent-start"),
        "{workspace_starts}"
    );
    let mut in_chat = hook_groups(&chat);
    let checked = in_chat.remove("PreToolUse").unwrap();
    assert_eq!(checked.len(), 1);
    assert_eq!(checked[0]["matcher"].as_str(), Some("apply_patch"));
    let command = checked[0].to_string();
    assert!(command.contains("internal check-writes"), "{command}");
    assert_eq!(in_chat, without_change_reports(hook_groups(&workspace)));
    assert_eq!(other_args(&chat), other_args(&workspace));
}

fn other_args(args: &[OsString]) -> Vec<&OsString> {
    let hooks =
        |arg: Option<&OsString>| arg.is_some_and(|arg| arg.to_string_lossy().starts_with("hooks."));
    (args.iter().enumerate())
        .filter(|(at, arg)| !hooks(Some(arg)) && !(*arg == "-c" && hooks(args.get(at + 1))))
        .map(|(_, arg)| arg)
        .collect()
}

fn hook_groups(args: &[OsString]) -> BTreeMap<String, Vec<toml::Value>> {
    (args.iter())
        .filter_map(|arg| arg.to_str()?.strip_prefix("hooks.")?.split_once('='))
        .filter(|(event, _)| *event != "state")
        .map(|(event, groups)| {
            let groups: toml::Value = toml::from_str(&format!("groups = {groups}")).unwrap();
            (
                event.to_owned(),
                groups["groups"].as_array().unwrap().clone(),
            )
        })
        .collect()
}

fn without_change_reports(
    groups: BTreeMap<String, Vec<toml::Value>>,
) -> BTreeMap<String, Vec<toml::Value>> {
    let reports = |group: &toml::Value| group.to_string().contains("internal edit");
    (groups.into_iter())
        .map(|(event, groups)| {
            (
                event,
                groups.into_iter().filter(|group| !reports(group)).collect(),
            )
        })
        .filter(|(_, groups): &(String, Vec<toml::Value>)| !groups.is_empty())
        .collect()
}

#[test]
fn proxied_codex_sends_the_provider_its_config_uses_to_the_proxy() {
    let home = tempfile::tempdir().unwrap();
    let codex = home.path().join(".codex");
    std::fs::create_dir_all(&codex).unwrap();
    let routed = |config: Option<&str>| {
        match config {
            Some(config) => std::fs::write(codex.join("config.toml"), config).unwrap(),
            None => drop(std::fs::remove_file(codex.join("config.toml"))),
        }
        let mut args = Codex.hook_args(WITH_WORKTREE, true).unwrap();
        assert_eq!(args.last().unwrap(), PROVIDER);
        let placeholder = args.len() - 1;
        let configured = BTreeMap::from([("CODEX_HOME".to_owned(), codex.clone().into())]);
        let environment = AgentEnvironment {
            home: home.path(),
            configured: &configured,
            inherited: &crate::env::Environment::default(),
            removed: &Default::default(),
            acp_sessions: None,
        };
        let routing = super::super::Routing {
            url: "http://127.0.0.1:4000",
            directory: home.path(),
            private: home.path(),
            replaces_credentials: false,
        };
        Codex
            .route_through_proxy(&mut args, &routing, &environment)
            .map(|()| args.split_off(placeholder))
    };
    let custom = routed(Some("model_provider = 'cliproxy'\n")).unwrap();
    assert!(
        custom
            .iter()
            .any(|arg| arg == "model_providers.cliproxy.base_url=\"http://127.0.0.1:4000\""),
        "{custom:?}"
    );
    for config in [None, Some("model_provider = 'openai'\n")] {
        let builtin = routed(config).unwrap();
        assert_eq!(builtin[1], "model_provider=\"shoal-proxy\"");
        let provider = builtin[3].to_str().unwrap();
        assert!(
            provider.contains(r#"base_url="http://127.0.0.1:4000""#),
            "{provider}"
        );
    }
    assert!(routed(Some("model_provider = 'oss'\n")).is_err());
    assert!(
        !Codex
            .hook_args(WITH_WORKTREE, false)
            .unwrap()
            .iter()
            .any(|arg| arg == PROVIDER)
    );
}

#[test]
fn each_mcp_server_replaces_codexs_own_whole() {
    let server = crate::config::mcp::Server {
        command: "xcrun".into(),
        args: vec!["mcpbridge".into()],
        env: [("LOG".to_owned(), "1 \"quoted\"".to_owned())].into(),
        enabled: true,
    };
    let args = Codex.mcp_args(&[("xcode", &server)]);
    let [flag, value] = args.as_slice() else {
        panic!("one override: {args:?}")
    };
    assert_eq!(flag, "-c");
    // The value is the TOML line Codex reads, setting the server's table.
    let (key, table) = value.to_str().unwrap().split_once('=').unwrap();
    assert_eq!(key, "mcp_servers.xcode");
    let config: toml::Table = toml::from_str(&format!("server = {table}")).unwrap();
    assert_eq!(
        config["server"],
        toml::toml! {
            command = "xcrun"
            args = ["mcpbridge"]
            env = { LOG = "1 \"quoted\"" }
        }
        .into()
    );
}

fn launch_state(space: AgentSpace, path: &str) -> toml::Table {
    let args = config_overrides(space, path);
    let states: Vec<_> = args
        .as_chunks::<2>()
        .0
        .iter()
        .filter_map(|pair| pair[1].to_str()?.strip_prefix("hooks.state="))
        .collect();
    let [state] = states.as_slice() else {
        panic!("{args:?}")
    };
    let config: toml::Table = toml::from_str(&format!("state={state}")).unwrap();
    config["state"].as_table().unwrap().clone()
}

#[test]
fn workspace_approvals_match_codex_discovery() {
    let expected: toml::Table = toml::from_str(include_str!("hook-state.toml")).unwrap();
    assert_eq!(launch_state(WITH_WORKTREE, "/bin/shoal"), expected);
}

#[test]
fn a_move_recomputes_only_the_chats_own_approvals() {
    let original = launch_state(WITHOUT_WORKTREE, "/bin/shoal");
    let moved = launch_state(WITHOUT_WORKTREE, "'/new dir/shoal'");
    let workspace = launch_state(WITH_WORKTREE, "'/new dir/shoal'");
    assert_eq!(
        original.keys().collect::<Vec<_>>(),
        moved.keys().collect::<Vec<_>>()
    );
    assert_eq!(moved.len(), 11);
    for (key, entry) in moved {
        assert_ne!(entry, original[&key], "{key}");
        // A chat checks its writes there, where a workspace records its edits.
        let own = key.contains(":pre_tool_use:");
        assert_eq!(entry != workspace[&key], own, "{key}");
    }
}

#[test]
fn unrecognized_declarations_stay_unapproved_without_shifting_positions() {
    let command = serde_json::json!({"type":"command","command":"true","timeout":10});
    let groups = serde_json::json!({
        "Unknown": [{"hooks":[command]}],
        "Stop": [
            {"hooks":[{"type":"other"}]},
            {"hooks":[command], "unknown":true},
            {"hooks":[command,command]}
        ]
    });
    let state = approvals::state(groups.as_object().unwrap());
    let state = state.as_table().unwrap();
    assert_eq!(state.len(), 2);
    assert_eq!(
        state["/<session-flags>/config.toml:stop:2:0"],
        state["/<session-flags>/config.toml:stop:2:1"]
    );
}
