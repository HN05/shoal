use crate::support;

use serde_json::{Value, json};
use std::{sync::Arc, time::Duration};
use support::printed;
use tokio::{
    net::{UnixListener, UnixStream},
    sync::Notify,
    task::JoinSet,
};

fn workspace(index: usize) -> Value {
    json!({
        "id": index.to_string(), "kind": "workspace", "repository_id": "repo",
        "name": format!("workspace-{index:02}"), "path": "/unused",
        "branch": "branch", "state": "ready",
        "checkout": {"state": "created", "base": {"commit": "abc"}, "git_dir": "/admin"},
        "space_state": {"presence": {"state": "ready"}, "agent": {"state": "none"},
            "work": {"blocked": false}, "retention": []},
        "started_at": 0, "workdir": {"kind": "worktree", "path": "/unused", "workspace": {
            "id": index.to_string(), "name": format!("workspace-{index:02}"), "branch": "branch",
        }},
    })
}

async fn read(stream: &mut UnixStream) -> Value {
    let request = support::fake_daemon::read_request_async(stream).await;
    assert_eq!(request["scope"], "test-scope");
    request
}

async fn reply(stream: &mut UnixStream, request: &Value, kind: &str, data: Value) {
    support::fake_daemon::write_reply_async(stream, request, json!({"type": kind, "data": data}))
        .await;
}

async fn overview_responses(listener: UnixListener, noun: &str, count: usize) {
    let (mut stream, _) = listener.accept().await.unwrap();
    let request = read(&mut stream).await;
    assert_eq!(request["method"]["list_spaces"]["question"], "control");
    reply(
        &mut stream,
        &request,
        "spaces",
        (0..count).map(workspace).collect(),
    )
    .await;
    let release_first = Arc::new(Notify::new());
    let mut responses = JoinSet::new();
    for _ in 0..count {
        let (mut stream, _) = listener.accept().await.unwrap();
        let request = read(&mut stream).await;
        let method = format!("{noun}_overview");
        let index: usize = request["method"][&method]["workspace"]
            .as_str()
            .unwrap()
            .parse()
            .unwrap();
        let release_first = release_first.clone();
        let noun = noun.to_owned();
        responses.spawn(async move {
            if index == 0 && count > 1 {
                // A later request outside the initial window must be admitted.
                release_first.notified().await;
            }
            if index == 1 {
                reply(
                    &mut stream,
                    &request,
                    "error",
                    json!({"code": "operation_failed", "message": "controlled failure"}),
                )
                .await;
            } else {
                let data = if noun == "port" {
                    json!({"workspace": workspace(index), "reserved": []})
                } else {
                    json!({"pools": [], "leases": []})
                };
                reply(&mut stream, &request, &format!("{noun}_overview"), data).await;
            }
        });
    }
    release_first.notify_one();
    while let Some(result) = responses.join_next().await {
        result.unwrap();
    }
}

#[tokio::test]
async fn all_workspace_overviews_preserve_json_text_scope_and_exit_status() {
    for noun in ["port", "resource"] {
        for count in [1, 8] {
            for json in [true, false] {
                let root = support::home::Home::new();
                let listener = support::fake_daemon::bind_fake_daemon(root.path());
                listener.set_nonblocking(true).unwrap();
                let listener = UnixListener::from_std(listener).unwrap();
                let mut command = support::cli(root.path());
                command.env("SHOAL_SCOPE_TOKEN", "test-scope");
                if json {
                    command.arg("--json");
                }
                command.args(["leases", noun, "--all"]);
                let mut command = tokio::process::Command::from(command);
                command.kill_on_drop(true);
                let (output, ()) = tokio::time::timeout(Duration::from_secs(60), async {
                    tokio::join!(command.output(), overview_responses(listener, noun, count))
                })
                .await
                .expect("overview collection stalled");
                let output = output.unwrap();
                assert_eq!(
                    output.status.code(),
                    Some(i32::from(count > 1)),
                    "{}",
                    printed(&output)
                );
                assert!(output.stderr.is_empty(), "{}", printed(&output));
                if json {
                    let values: Vec<Value> = serde_json::from_slice(&output.stdout).unwrap();
                    assert_eq!(values.len(), count);
                    for (index, value) in values.iter().enumerate() {
                        if index == 1 {
                            assert_eq!(value["workspace"]["id"], index.to_string());
                            assert_eq!(value["error"], "controlled failure");
                            assert_eq!(value.as_object().unwrap().len(), 2);
                        } else if noun == "port" {
                            assert_eq!(value["workspace"]["id"], index.to_string());
                            assert_eq!(value["reserved"], json!([]));
                        } else {
                            assert_eq!(value["workspace"]["id"], index.to_string());
                            assert_eq!(value["pools"], json!([]));
                            assert_eq!(value["leases"], json!([]));
                            assert_eq!(value.as_object().unwrap().len(), 3);
                        }
                    }
                } else {
                    // Each workspace's section opens with its name, or its
                    // name and the failure, in order.
                    let text = String::from_utf8(output.stdout).unwrap();
                    let headers: Vec<&str> = text
                        .lines()
                        .filter(|line| line.starts_with("workspace-"))
                        .collect();
                    let expected: Vec<String> = (0..count)
                        .map(|index| {
                            if index == 1 {
                                format!("workspace-{index:02}: controlled failure")
                            } else {
                                format!("workspace-{index:02}")
                            }
                        })
                        .collect();
                    assert_eq!(headers, expected);
                }
            }
        }
    }
}
