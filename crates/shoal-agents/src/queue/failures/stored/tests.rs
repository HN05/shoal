use super::StoredFailedLaunch;

/// Failed launches as their records keep them: each plan, each failure,
/// and each optional part present and absent.
pub(crate) fn samples() -> Vec<StoredFailedLaunch> {
    let mut samples = written();
    samples.extend(ranked());
    samples
}

/// Ranked launches with each of the agent settings a start may give.
fn ranked() -> Vec<StoredFailedLaunch> {
    let settings = shoal_protocol::test_support::agent_tiers::settings();
    (settings.into_iter().enumerate())
        .map(|(at, settings)| {
            let at = at + 4;
            serde_json::from_value(serde_json::json!({
                "id": format!("failed-{at}"),
                "space_id": format!("chat-{at}"),
                "plan": {"launch": {"agent_settings": settings, "ranked": true}},
                "env": {},
                "agent": "claude",
                "created_at": 1795721037,
                "error": "setup failed",
                "failed_at": 1795721040,
                "name": "fix-login"
            }))
            .unwrap()
        })
        .collect()
}

fn written() -> Vec<StoredFailedLaunch> {
    serde_json::from_value(serde_json::json!([
        {
            "id": "failed-0",
            "space_id": "chat-0",
            "repository_id": "app",
            "issue_labels": [
                "bug",
                "area/daemon"
            ],
            "plan": {
                "launch": {
                    "args": [
                        "--fast"
                    ],
                    "env": {
                        "TERM": "xterm"
                    },
                    "fork": "parent-session",
                    "here": true,
                    "issue": "https://forge.example/team/repo/issues/7",
                    "model": {
                        "effort": "high",
                        "model": "opus"
                    },
                    "now": true,
                    "prompt": "Fix the login",
                    "replace": true,
                    "run": "https://forge.example/team/repo/actions/runs/3"
                },
                "pr": "12"
            },
            "env": {
                "TERM": "xterm"
            },
            "narrowing": {
                "merge": "gate",
                "push": "propose"
            },
            "priority": 80,
            "source": {
                "kind": "trigger",
                "name": "nightly",
                "firing": "nightly"
            },
            "agent": "claude",
            "created_at": 1795721037,
            "error": "its space left this machine, where shoal resume queues it again",
            "failed_at": 1795721040,
            "issue_title": "Fix the login",
            "mode": "worker",
            "name": "fix-login",
            "scope": "coordinator",
            "set_aside": "left"
        },
        {
            "id": "failed-1",
            "space_id": "chat-1",
                "plan": {
                "launch": {
                    "model": {
                        "model": "sonnet"
                    }
                }
            },
            "env": {},
            "narrowing": {
                "control_any_space": "propose"
            },
            "source": {
                "kind": "manual"
            },
            "agent": "claude",
            "created_at": 1795721037,
            "error": "setup failed",
            "failed_at": 1795721040,
            "name": "fix-login"
        },
        {
            "id": "failed-2",
            "space_id": "chat-2",
            "plan": {
                "launch": {
                    "model": {
                        "effort": "low"
                    }
                }
            },
            "env": {},
            "agent": "claude",
            "created_at": 1795721037,
            "error": "it waits for the resume of its restored space's agents",
            "failed_at": 1795721040,
            "name": "fix-login",
            "set_aside": "restored",
            "assignment_blockers": [["https://forge.example/team/repo/pulls/4"]],
            "blockers": [
                "https://forge.example/team/repo/pulls/4", {"space":"dependency"}
            ]
        },
        {
            "id": "failed-3",
            "space_id": "chat-3",
            "plan": {
                "launch": {}
            },
            "env": {},
            "agent": "claude",
            "created_at": 1795721037,
            "error": "setup failed",
            "failed_at": 1795721040,
            "name": "fix-login"
        }
    ]))
    .unwrap()
}
