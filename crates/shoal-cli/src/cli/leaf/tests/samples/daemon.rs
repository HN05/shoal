//! What `shoal daemon` and `shoal update` print: an installed service or
//! its definition, a daemon started, stopped or kept running, and an update.
use anyhow::Result;
use serde_json::json;

use crate::cli::leaf::tests::decoded;
use crate::client::output::daemon::{DaemonExit, DaemonInstall, DaemonStart};
use crate::client::output::update::Update;

pub(in crate::cli::leaf::tests) fn installed() -> Result<Vec<DaemonInstall>> {
    decoded(vec![
        json!({
            "config": "/home/user/src/repo-0/config",
            "config_created": true,
            "installed_terminal_hosts": ["herdr", "rex", "zmx", "tmux", "zellij", "terminal"],
            "linger": true,
            "path": "/usr/local/bin:/usr/bin:/bin",
            "path_agents": ["claude", "codex"],
            "restart_needed": true,
            "running": true,
            "service_file": "/home/user/src/repo-0/service_file",
            "shell_init": "shell_init 0",
        }),
        json!({
            "config": "/home/user/src/repo-1/config",
            "config_created": false,
            "installed_terminal_hosts": [],
            "linger": null,
            "path": "/usr/bin:/bin",
            "path_agents": null,
            "restart_needed": false,
            "running": true,
            "service_file": "/home/user/src/repo-1/service_file",
            "shell_init": "shell_init 1",
        }),
        json!({"content": "content 1", "path": "/home/user/src/repo-1/path"}),
    ])
}

pub(in crate::cli::leaf::tests) fn started() -> Result<Vec<DaemonStart>> {
    decoded(vec![
        json!({
            "config": "/home/user/src/repo-0/config",
            "config_created": true,
            "installed_terminal_hosts": ["herdr", "rex", "zmx", "tmux", "zellij", "terminal"],
            "linger": true,
            "path": "/usr/local/bin:/usr/bin:/bin",
            "path_agents": ["claude", "codex"],
            "restart_needed": true,
            "running": true,
            "service_file": "/home/user/src/repo-0/service_file",
            "shell_init": "shell_init 0",
        }),
        json!({
            "config": "/home/user/src/repo-1/config",
            "config_created": false,
            "installed_terminal_hosts": [],
            "linger": null,
            "path": "/usr/bin:/bin",
            "path_agents": null,
            "restart_needed": false,
            "running": true,
            "service_file": "/home/user/src/repo-1/service_file",
            "shell_init": "shell_init 1",
        }),
        json!({"running": false}),
        json!({
            "running": true,
            "stopped_spaces": [5],
            "stopped_work": true,
            "waited_for": [
                {
                    "kind": "workspace",
                    "state": "preparing",
                    "workspace": {
                        "id": "8399cf16-eaf4-4b70-8fa5-d29d48557f98",
                        "name": "Plan",
                        "number": 5,
                    },
                },
                {
                    "kind": "operation",
                    "operation": "prepare",
                    "workspace": {
                        "id": "8399cf16-eaf4-4b70-8fa5-d29d48557f99",
                        "name": "fix-login",
                        "number": 6,
                    },
                },
                {
                    "kind": "command",
                    "workspace": {
                        "id": "8399cf16-eaf4-4b70-8fa5-d29d48557f9a",
                        "name": "laptop",
                        "number": 7,
                    },
                },
                {"kind": "other"},
                {
                    "kind": "workspace",
                    "state": "ready",
                    "workspace": {
                        "id": "8399cf16-eaf4-4b70-8fa5-d29d48557f9c",
                        "name": "fix-login",
                        "number": 9,
                    },
                },
                {
                    "kind": "workspace",
                    "state": "stopping",
                    "workspace": {
                        "id": "8399cf16-eaf4-4b70-8fa5-d29d48557f9d",
                        "name": "laptop",
                        "number": 10,
                    },
                },
                {
                    "kind": "workspace",
                    "state": "removing",
                    "workspace": {
                        "id": "8399cf16-eaf4-4b70-8fa5-d29d48557f9e",
                        "name": "Plan",
                        "number": 11,
                    },
                },
                {
                    "kind": "operation",
                    "operation": "open_pull",
                    "workspace": {
                        "id": "8399cf16-eaf4-4b70-8fa5-d29d48557f9f",
                        "name": "fix-login",
                        "number": 12,
                    },
                },
            ],
        }),
        json!({
            "running": false,
            "waited_for": [
                {
                    "kind": "workspace",
                    "state": "reconciling",
                    "workspace": {
                        "id": "8399cf16-eaf4-4b70-8fa5-d29d48557f99",
                        "name": "fix-login",
                        "number": 6,
                    },
                },
                {
                    "kind": "workspace",
                    "state": "restoring",
                    "workspace": {
                        "id": "8399cf16-eaf4-4b70-8fa5-d29d48557f9a",
                        "name": "laptop",
                        "number": 7,
                    },
                },
                {
                    "kind": "operation",
                    "operation": "merge",
                    "workspace": {
                        "id": "8399cf16-eaf4-4b70-8fa5-d29d48557f9b",
                        "name": "Plan",
                        "number": 8,
                    },
                },
                {
                    "kind": "workspace",
                    "state": "updating",
                    "workspace": {
                        "id": "8399cf16-eaf4-4b70-8fa5-d29d48557f9c",
                        "name": "fix-login",
                        "number": 9,
                    },
                },
                {
                    "kind": "workspace",
                    "state": "failed",
                    "workspace": {
                        "id": "8399cf16-eaf4-4b70-8fa5-d29d48557f9d",
                        "name": "laptop",
                        "number": 10,
                    },
                },
                {
                    "kind": "operation",
                    "operation": "unmerge",
                    "workspace": {
                        "id": "8399cf16-eaf4-4b70-8fa5-d29d48557f9e",
                        "name": "Plan",
                        "number": 11,
                    },
                },
                {
                    "kind": "operation",
                    "operation": "push",
                    "workspace": {
                        "id": "8399cf16-eaf4-4b70-8fa5-d29d48557f9f",
                        "name": "fix-login",
                        "number": 12,
                    },
                },
                {
                    "kind": "operation",
                    "operation": "move",
                    "workspace": {
                        "id": "8399cf16-eaf4-4b70-8fa5-d29d48557fa0",
                        "name": "laptop",
                        "number": 13,
                    },
                },
            ],
        }),
        json!({
            "running": true,
            "stopped_spaces": [7],
            "stopped_work": true,
            "waited_for": [
                {
                    "kind": "operation",
                    "operation": "finish_move",
                    "workspace": {
                        "id": "8399cf16-eaf4-4b70-8fa5-d29d48557f9a",
                        "name": "laptop",
                        "number": 7,
                    },
                },
            ],
        }),
    ])
}

pub(in crate::cli::leaf::tests) fn exited() -> Result<Vec<DaemonExit>> {
    decoded(vec![
        json!({
            "blocked_by": [
                {
                    "kind": "workspace",
                    "state": "preparing",
                    "workspace": {
                        "id": "8399cf16-eaf4-4b70-8fa5-d29d48557f96",
                        "name": "fix-login",
                        "number": 3,
                    },
                },
                {
                    "kind": "operation",
                    "operation": "prepare",
                    "workspace": {
                        "id": "8399cf16-eaf4-4b70-8fa5-d29d48557f97",
                        "name": "laptop",
                        "number": 4,
                    },
                },
                {
                    "kind": "command",
                    "workspace": {
                        "id": "8399cf16-eaf4-4b70-8fa5-d29d48557f98",
                        "name": "Plan",
                        "number": 5,
                    },
                },
                {"kind": "other"},
                {
                    "kind": "workspace",
                    "state": "ready",
                    "workspace": {
                        "id": "8399cf16-eaf4-4b70-8fa5-d29d48557f9a",
                        "name": "laptop",
                        "number": 7,
                    },
                },
                {
                    "kind": "operation",
                    "operation": "open_pull",
                    "workspace": {
                        "id": "8399cf16-eaf4-4b70-8fa5-d29d48557f9b",
                        "name": "Plan",
                        "number": 8,
                    },
                },
                {
                    "kind": "workspace",
                    "state": "stopping",
                    "workspace": {
                        "id": "8399cf16-eaf4-4b70-8fa5-d29d48557f9c",
                        "name": "fix-login",
                        "number": 9,
                    },
                },
                {
                    "kind": "workspace",
                    "state": "removing",
                    "workspace": {
                        "id": "8399cf16-eaf4-4b70-8fa5-d29d48557f9d",
                        "name": "laptop",
                        "number": 10,
                    },
                },
            ],
            "running": true,
        }),
        json!({"running": false}),
        json!({
            "blocked_by": [
                {
                    "kind": "workspace",
                    "state": "reconciling",
                    "workspace": {
                        "id": "8399cf16-eaf4-4b70-8fa5-d29d48557f98",
                        "name": "Plan",
                        "number": 5,
                    },
                },
                {
                    "kind": "workspace",
                    "state": "restoring",
                    "workspace": {
                        "id": "8399cf16-eaf4-4b70-8fa5-d29d48557f99",
                        "name": "fix-login",
                        "number": 6,
                    },
                },
                {
                    "kind": "workspace",
                    "state": "updating",
                    "workspace": {
                        "id": "8399cf16-eaf4-4b70-8fa5-d29d48557f9a",
                        "name": "laptop",
                        "number": 7,
                    },
                },
                {
                    "kind": "operation",
                    "operation": "merge",
                    "workspace": {
                        "id": "8399cf16-eaf4-4b70-8fa5-d29d48557f9b",
                        "name": "Plan",
                        "number": 8,
                    },
                },
                {
                    "kind": "workspace",
                    "state": "failed",
                    "workspace": {
                        "id": "8399cf16-eaf4-4b70-8fa5-d29d48557f9c",
                        "name": "fix-login",
                        "number": 9,
                    },
                },
                {
                    "kind": "operation",
                    "operation": "unmerge",
                    "workspace": {
                        "id": "8399cf16-eaf4-4b70-8fa5-d29d48557f9d",
                        "name": "laptop",
                        "number": 10,
                    },
                },
                {
                    "kind": "operation",
                    "operation": "push",
                    "workspace": {
                        "id": "8399cf16-eaf4-4b70-8fa5-d29d48557f9e",
                        "name": "Plan",
                        "number": 11,
                    },
                },
                {
                    "kind": "operation",
                    "operation": "move",
                    "workspace": {
                        "id": "8399cf16-eaf4-4b70-8fa5-d29d48557f9f",
                        "name": "fix-login",
                        "number": 12,
                    },
                },
            ],
            "running": true,
        }),
        json!({
            "running": false,
            "stopped_spaces": [6],
            "stopped_work": false,
            "waited_for": [
                {
                    "kind": "operation",
                    "operation": "finish_move",
                    "workspace": {
                        "id": "8399cf16-eaf4-4b70-8fa5-d29d48557f99",
                        "name": "fix-login",
                        "number": 6,
                    },
                },
            ],
        }),
    ])
}

pub(in crate::cli::leaf::tests) fn updates() -> Result<Vec<Update>> {
    decoded(vec![
        json!({
            "latest": "0.22.0",
            "path": "/home/user/src/repo-0/path",
            "previous": "0.22.0",
            "updated": true,
            "version": "0.22.0",
        }),
        json!({
            "path": "/home/user/src/repo-1/path",
            "updated": false,
            "version": "0.22.1",
        }),
    ])
}
