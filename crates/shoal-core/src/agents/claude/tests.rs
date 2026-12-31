use super::*;
use crate::agents::AgentWorktree;
use crate::agents::tests::{WITH_WORKTREE, WITHOUT_WORKTREE};

fn settings_of(args: &[OsString]) -> Value {
    assert_eq!(args[0], "--settings");
    serde_json::from_str(args[1].to_str().unwrap()).unwrap()
}

#[test]
fn a_workspace_agent_may_not_stop_itself_without_a_check() {
    let settings = settings_of(&Claude.hook_args(WITH_WORKTREE, false).unwrap());
    let allow = settings["permissions"]["allow"].as_array().unwrap();
    assert!(
        allow.contains(&json!("Bash(shoal stop --leftovers)")),
        "{allow:?}"
    );
    // Plain stop would stop the agent itself.
    for rule in ["Bash(shoal stop)", "Bash(shoal stop *)"] {
        assert!(!allow.contains(&json!(rule)), "{rule}: {allow:?}");
    }
}

#[test]
fn auto_mode_learns_that_the_workspace_branch_is_the_agents_own() {
    let settings = settings_of(&Claude.hook_args(WITH_WORKTREE, false).unwrap());
    let environment = settings["autoMode"]["environment"].as_array().unwrap();
    // Claude Code keeps its own entries.
    assert_eq!(environment[0], "$defaults");
    assert_eq!(environment.len(), 2, "{environment:?}");
    let own = environment[1].as_str().unwrap();
    for named in ["`fix-login`", "`fix-login-redirect`"] {
        assert!(own.contains(named), "{named}: {own}");
    }
    let detached = AgentSpace {
        worktree: Some(AgentWorktree { branch: None }),
        ..WITH_WORKTREE
    };
    let settings = settings_of(&Claude.hook_args(detached, false).unwrap());
    assert!(settings.get("autoMode").is_none(), "{settings}");
}

#[test]
fn stop_failure_errors_name_the_turn_failure() {
    for (error, failure) in [
        ("rate_limit", Some(TurnFailure::RateLimited)),
        ("overloaded", Some(TurnFailure::Overloaded)),
        ("server_error", Some(TurnFailure::ServerError)),
        ("authentication_failed", Some(TurnFailure::Other)),
    ] {
        let event = json!({"hook_event_name": "StopFailure", "error": error});
        assert_eq!(Claude.turn_failure(&event), failure, "{error}");
    }
    assert_eq!(
        Claude.turn_failure(&json!({"hook_event_name": "Stop"})),
        None
    );
}

#[test]
fn an_interrupted_turn_reports_that_an_interrupt_ended_it() {
    let settings = settings_of(&Claude.hook_args(WITH_WORKTREE, false).unwrap());
    let interrupt = settings["hooks"]["Interrupt"].to_string();
    let reports = "internal turn-interrupted --integration claude";
    assert!(interrupt.contains(reports), "{interrupt}");
}

#[test]
fn a_task_notification_is_a_prompt_claude_code_queued_itself() {
    let notification = "<task-notification>\n<summary>Background command completed</summary>\n</task-notification>";
    assert!(Claude.queued_itself(notification));
    assert!(!Claude.queued_itself("Use SQLite."));
    // A user who quotes a notification still typed the prompt.
    assert!(!Claude.queued_itself(&format!("Why did this end?\n{notification}")));
}

#[test]
fn a_stop_failure_states_the_reset_its_upstream_error_names() {
    let now = UnixTime::from_seconds(1_000);
    let event = |details: &str, message: &str| json!({"error": "rate_limit", "error_details": details, "last_assistant_message": message});
    let reset = |event: &Value| Claude.stated_reset(event, now).map(|at| at.seconds());
    assert_eq!(
        reset(&event("resets in 60s", "retry after 90s")),
        Some(1_060)
    );
    assert_eq!(
        reset(&event("rate limited", "retry after 90s")),
        Some(1_090)
    );
    assert_eq!(reset(&event("rate limited", "rate limited")), None);
}

#[test]
fn an_agent_without_a_worktree_runs_every_hook_but_those_that_need_one() {
    let chat = settings_of(&Claude.hook_args(WITHOUT_WORKTREE, false).unwrap());
    let workspace = settings_of(&Claude.hook_args(WITH_WORKTREE, false).unwrap());
    let mut shared = workspace["hooks"].as_object().unwrap().clone();
    for event in ["WorktreeCreate", "WorktreeRemove"] {
        assert!(shared.remove(event).is_some(), "{event}");
    }
    for event in ["PreToolUse", "PostToolUse", "PostToolUseFailure"] {
        let groups = shared[event].as_array_mut().unwrap();
        let reports = |group: &Value| group.to_string().contains("internal edit");
        assert!(groups.iter().any(reports), "{event}");
        groups.retain(|group| !reports(group));
    }
    let brief = shared["SubagentStart"].as_array_mut().unwrap().pop();
    let brief = brief.unwrap().to_string();
    assert!(brief.contains("subagent-start"), "{brief}");
    let mut hooks = chat["hooks"].as_object().unwrap().clone();
    let before_tools = hooks["PreToolUse"].as_array_mut().unwrap();
    let checks = |group: &Value| group.to_string().contains("internal check-writes");
    let checked: Vec<Value> = before_tools.extract_if(.., |group| checks(group)).collect();
    assert_eq!(checked.len(), 1);
    assert_eq!(checked[0]["matcher"], "Edit|Write|MultiEdit|NotebookEdit");
    assert_eq!(hooks, shared);
    assert_eq!(chat["permissions"], workspace["permissions"]);
    assert!(chat.get("autoMode").is_none(), "{chat}");
}

/// The reason the refusing `PreToolUse` group of `settings` gives for `tool`,
/// from running its hook as Claude Code would.
fn refusal_reason(settings: &Value, tool: &str) -> String {
    let groups = settings["hooks"]["PreToolUse"].as_array().unwrap();
    let refusing: Vec<&Value> = (groups.iter())
        .filter(|group| {
            let matcher = group["matcher"].as_str().unwrap_or_default();
            matcher.split('|').any(|name| name == tool)
        })
        .collect();
    let [group] = refusing.as_slice() else {
        panic!("{tool}: {groups:?}");
    };
    let command = group["hooks"][0]["command"].as_str().unwrap();
    let output = std::process::Command::new("sh")
        .args(["-c", command])
        .output()
        .unwrap();
    let printed: Value = serde_json::from_slice(&output.stdout).unwrap();
    let decision = &printed["hookSpecificOutput"];
    assert_eq!(decision["permissionDecision"], "deny", "{tool}: {printed}");
    decision["permissionDecisionReason"]
        .as_str()
        .unwrap()
        .to_owned()
}

#[test]
fn claude_codes_own_timer_tools_are_refused_with_shoals_timer() {
    for space in [WITHOUT_WORKTREE, WITH_WORKTREE] {
        let settings = settings_of(&Claude.hook_args(space, false).unwrap());
        for tool in ["ScheduleWakeup", "CronCreate", "CronDelete"] {
            let reason = refusal_reason(&settings, tool);
            assert!(reason.contains("shoal sleep --for"), "{tool}: {reason}");
        }
    }
}

#[test]
fn claude_codes_question_dialog_is_refused_with_a_shoal_thread() {
    for space in [WITHOUT_WORKTREE, WITH_WORKTREE] {
        let settings = settings_of(&Claude.hook_args(space, false).unwrap());
        let reason = refusal_reason(&settings, "AskUserQuestion");
        for command in ["shoal thread open", "shoal send", "shoal ready"] {
            assert!(reason.contains(command), "{command}: {reason}");
        }
    }
}

#[test]
fn a_refused_shell_call_is_recorded_and_its_batch_given_the_note() {
    for space in [WITHOUT_WORKTREE, WITH_WORKTREE] {
        let settings = settings_of(&Claude.hook_args(space, false).unwrap());
        let [refused] = settings["hooks"]["PermissionDenied"]
            .as_array()
            .unwrap()
            .as_slice()
        else {
            panic!("{settings}");
        };
        assert_eq!(refused["matcher"], "Bash");
        let command = refused["hooks"][0]["command"].as_str().unwrap();
        assert!(
            command.contains("internal refused-call --integration claude"),
            "{command}"
        );
        let [batch] = settings["hooks"]["PostToolBatch"]
            .as_array()
            .unwrap()
            .as_slice()
        else {
            panic!("{settings}");
        };
        let command = batch["hooks"][0]["command"].as_str().unwrap();
        let temp = tempfile::tempdir().unwrap();
        let output = std::process::Command::new("sh")
            .args(["-c", command])
            .env("TMPDIR", temp.path())
            .output()
            .unwrap();
        assert!(output.status.success(), "{command}");
        assert!(output.stdout.is_empty(), "{command}");
    }
}

#[test]
fn refusal_events_name_the_refused_shell_call_and_the_batchs_calls() {
    use crate::agents::refused_calls::RefusalEvent;
    let refused = |tool: &str| {
        json!({
            "hook_event_name": "PermissionDenied",
            "tool_name": tool,
            "tool_input": {"command": "shoal list | jq ."},
            "tool_use_id": "toolu_01",
            "reason": "Unsanctioned Communication",
        })
    };
    assert_eq!(
        Claude.refusal_event(&refused("Bash")),
        Some(RefusalEvent::Refused {
            call: "toolu_01".into(),
            command: "shoal list | jq .".into(),
        })
    );
    assert_eq!(Claude.refusal_event(&refused("WebFetch")), None);
    let batch = json!({
        "hook_event_name": "PostToolBatch",
        "tool_calls": [
            {"tool_name": "Bash", "tool_input": {}, "tool_use_id": "toolu_01"},
            {"tool_name": "Read", "tool_input": {}, "tool_use_id": "toolu_02"},
        ],
    });
    assert_eq!(
        Claude.refusal_event(&batch),
        Some(RefusalEvent::Batch {
            calls: vec!["toolu_01".into(), "toolu_02".into()],
        })
    );
}

#[test]
fn proxied_settings_send_api_requests_to_the_proxy() {
    assert_eq!(
        Claude.hook_args(WITH_WORKTREE, true).unwrap(),
        Claude.hook_args(WITH_WORKTREE, false).unwrap()
    );
    let mut args = Claude.hook_args(WITH_WORKTREE, true).unwrap();
    args.extend([
        "--settings".into(),
        json!({"autoMode": {"environment": ["$defaults", "mine"]}})
            .to_string()
            .into(),
    ]);
    let home = tempfile::tempdir().unwrap();
    let environment = AgentEnvironment {
        home: home.path(),
        configured: &Default::default(),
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
    Claude
        .route_through_proxy(&mut args, &routing, &environment)
        .unwrap();
    let settings: Value =
        serde_json::from_str(&std::fs::read_to_string(&args[1]).unwrap()).unwrap();
    assert_eq!(
        settings["env"]["ANTHROPIC_BASE_URL"],
        "http://127.0.0.1:4000"
    );
    let environment = settings["autoMode"]["environment"].as_array().unwrap();
    assert_eq!(environment.len(), 4, "{environment:?}");
    assert_eq!(environment[0], "$defaults");
    let branch = environment[1].as_str().unwrap();
    assert!(
        branch.contains("Git branch `fix-login-redirect`"),
        "{branch}"
    );
    assert_eq!(environment[2..], [json!("$defaults"), json!("mine")]);
}

#[test]
fn the_proxys_key_joins_the_agents_own_headers() {
    let none = |_: &str| None;
    let mine = |name: &str| (name == CUSTOM_HEADERS).then(|| "x-team: blue".into());
    let header = format!("{}: sk", crate::proxy::KEY_HEADER);
    assert_eq!(
        Claude.proxy_environment("sk", &none),
        [(CUSTOM_HEADERS, OsString::from(&header))]
    );
    assert_eq!(
        Claude.proxy_environment("sk", &mine),
        [(
            CUSTOM_HEADERS,
            OsString::from(format!("x-team: blue\n{header}"))
        )]
    );
}

#[test]
fn mcp_servers_join_the_users_own_in_one_joined_config() {
    let server = crate::config::mcp::Server {
        command: "xcrun".into(),
        args: vec!["mcpbridge".into()],
        env: [("LOG".to_owned(), "1".to_owned())].into(),
        enabled: true,
    };
    let args = Claude.mcp_args(&[("xcode", &server)]);
    let [arg] = args.as_slice() else {
        panic!("one argument: {args:?}")
    };
    let config = arg.to_str().unwrap().strip_prefix("--mcp-config=").unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(config).unwrap(),
        json!({"mcpServers": {"xcode": {
            "type": "stdio", "command": "xcrun", "args": ["mcpbridge"], "env": {"LOG": "1"},
        }}})
    );
}
