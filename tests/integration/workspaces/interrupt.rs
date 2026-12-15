use super::*;
use serde_json::json;

#[test]
fn a_refused_workspace_leaves_the_selected_chat_turn_running() {
    let fixture = Fixture::new();
    let (workspace, mut unplaced) = start_unplaced_agent(&fixture);
    let (mut agent, chat) = fixture.run_chat("planning", &[]);
    let scope = fixture.chat_scope(&chat);
    let report = json!({"set_agent_state": {"workspace": chat, "state": "working"}});
    let answer = fixture.request_as(report, Some(&scope));
    assert_ne!(answer["type"], "error", "{answer}");

    let refused = fixture.run(&["interrupt", &chat, &workspace]);
    assert!(!refused.status.success(), "{}", printed(&refused));
    let error = String::from_utf8_lossy(&refused.stderr);
    assert!(error.contains("none was interrupted"), "{error}");

    let interrupted = fixture.ok(&["interrupt", &chat]);
    assert_eq!(
        interrupted["interrupted"][0]["space"], "planning",
        "{interrupted}"
    );
    let idle = fixture.ok(&["interrupt", &chat]);
    assert_eq!(idle, json!({"interrupted": [], "failed": []}));
    assert_eq!(agent.try_wait().unwrap(), None);

    fixture.end_chat_agent(&chat);
    agent.wait().unwrap();
    fixture.ok(&["stop", &workspace]);
    unplaced.wait().unwrap();
}

fn start_unplaced_agent(fixture: &Fixture) -> (String, Child) {
    fixture.add("unplaced");
    let id = fixture.id("unplaced");
    let home = fixture.root.path();
    install_test_script(
        home.join("bin/codex"),
        format!(
            "#!/bin/sh\n'{}' internal agent-state working >/dev/null || exit 1\ntouch \"$HOME/working\"\nexec sleep 300\n",
            support::shoal_binary()
        ),
    );
    let mut child = fixture
        .command()
        .args(["start", "--in", &id, "--here", "--agent", "codex"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    wait_until("the workspace agent reported a turn", || {
        assert_eq!(child.try_wait().unwrap(), None);
        home.join("working").exists()
    });
    (id, child)
}
