//! Values other crates' tests build their spaces from, and the pins of
//! types' JSON shapes.
use std::path::Path;

use crate::model::{Completion, Space, Workspace};
use crate::progress::StepNumber;

pub mod end_causes;
pub mod generators;
pub mod pins;
pub mod states;

/// The step numbered `number`, as `shoal progress` shows it.
pub fn step_number(number: usize) -> StepNumber {
    number.to_string().parse().unwrap()
}

/// A ready workspace `id` of the repository `repository` on the branch
/// `branch`, with its worktree at `path`.
pub fn workspace(id: &str, repository: &str, branch: &str, path: &Path) -> Workspace {
    serde_json::from_value(serde_json::json!({
        "id": id,
        "number": 1,
        "name": branch,
        "repository_id": repository,
        "space_state": {"presence": {"state": "ready"}, "agent": {"state": "none"}, "work": {"blocked": false}, "retention": []},
        "workdir": {
            "kind": "worktree",
            "workspace": {"id": id, "name": branch, "branch": branch},
            "path": path,
        },
        "started_at": 0,
        "path": path,
        "branch": branch,
        "state": "ready",
        "checkout": {"state": "created", "base": {"commit": "abc"}, "git_dir": "/admin"},
        "error": null,
        "base_commit": null,
        "base_ref": null,
        "git_dir": null,
    }))
    .unwrap()
}

/// What `shoal done` records at the commit `abc`, which asks for cleanup.
pub fn completion() -> Completion {
    Completion {
        head: "abc".into(),
        cleanup: true,
        integrated: false,
        results: Vec::new(),
        summary: None,
        error: None,
    }
}

/// `space` with what [`completion`] records, in its record and its state.
pub fn finish<W: crate::model::RepositoryPart>(space: &mut crate::model::Space<W>) {
    let completion = completion();
    space.space_state.work.done = Some(crate::space_state::Done {
        head: completion.head.clone(),
        cleanup: completion.cleanup,
        integrated: completion.integrated,
    });
    space.completion = Some(completion);
}

/// The space `workspace` is.
pub fn space(workspace: &Workspace) -> Space {
    Space::from(workspace.clone())
}

/// The chat `id` in `mode` at `path`, the checkout of the repository
/// `repository` or else the `root_dir` of a chat without one.
pub fn chat(id: &str, repository: Option<&str>, mode: &str, path: &Path) -> crate::model::Space {
    let workdir = match repository {
        Some(_) => "checkout",
        None => "root_dir",
    };
    serde_json::from_value(serde_json::json!({
        "id": id,
        "space_state": {"presence": {"state": "ready"}, "agent": {"state": "none"}, "work": {"blocked": false}, "retention": []},
        "workdir": {"kind": workdir, "path": path},
        "number": 1,
        "name": id,
        "repository_id": repository,
        "mode": mode,
        "started_at": 0,
    }))
    .unwrap()
}

/// The repository `id` registered at its checkout `path`, its workspaces in
/// the directory above.
pub fn repository(id: &str, path: &Path) -> crate::model::Repository {
    serde_json::from_value(serde_json::json!({
        "id": id,
        "path": path,
        "source": path,
        "number": 1,
        "last_used": 0,
        "workspaces_dir": path.parent().unwrap(),
    }))
    .unwrap()
}

/// The running execution `id` of the space `space`, which registered nothing
/// of its processes or agent.
pub fn execution(id: &str, space: &str) -> crate::model::Execution {
    serde_json::from_value(serde_json::json!({
        "id": id,
        "space_id": space,
        "state": "running",
        "wrapper": null,
        "child": null,
        "group_id": null,
    }))
    .unwrap()
}

/// The event `event` of the workspace `id`, named `name`, with its worktree
/// at `path` and without a repository, branch, cause or error.
pub fn workspace_event(
    id: &str,
    name: &str,
    path: &Path,
    event: crate::events::SpaceEvent,
) -> crate::events::EventDetails {
    crate::events::EventDetails {
        space_id: id.into(),
        worktree: Some(crate::events::EventWorktree {
            path: path.to_owned(),
            branch: None,
        }),
        repository_id: None,
        name: name.into(),
        cause: None,
        error: None,
        event,
    }
}

/// Launches that together take every part of a launch's shape, for the pins
/// of the records that nest one.
pub fn launches() -> Vec<crate::launches::Launch> {
    let narrowings = permission_narrowings();
    let commit = "0123456789abcdef0123456789abcdef01234567";
    let launches = [
        serde_json::json!({
            "target": "https://forge.example/team/repo/issues/12", "repository": "team/repo",
            "branch": "fix", "path": "/work/fix", "base": "main", "git_profile": "work",
            "issue": "pick", "pr": {"named": "12"},
            "ci": {"named": "https://forge.example/team/repo/actions/runs/3"},
            "copy": "current", "checkpoint": 2,
            "carried_copy": {"files": commit, "name": "fix-copy"},
            "skip_setup": true, "disposable": true, "in": {"space": "3"}, "replace": true,
            "mode": "worker", "agent": "claude", "model": {"model": "opus", "effort": "high"},
            "fork": "session-1", "name": "Fix login", "priority": 75,
            "permissions": narrowings[0],
            "parent": "3", "blockers": ["12"], "now": true, "here": true,
            "needs_this_machine": true, "task": ["Fix the login"], "prompt": "Start here",
            "setup": "repository", "directory": "/repo", "env": {"TERM": "xterm"},
            "setup_env": {"PATH": "/usr/bin"}, "unplaceable": "no terminal host",
            "machine": "laptop",
            "forwarded": {
                "origin": "https://forge.example/team/repo.git", "base_branch": "main",
                "commit": commit, "tracked_config": "[pr]\n",
            },
        }),
        serde_json::json!({
            "issue": {"named": "12"}, "pr": "pick", "ci": "pick", "copy": {"space": "4"},
            "fork_from": {"space": "4"}, "in": "current", "reads": ["5"], "model": {"effort": "low"},
            "setup": "config", "claim": "shared",
            "permissions": narrowings[1],
            "forwarded": {},
        }),
        serde_json::json!({
            "model": {"model": "sonnet"},
            "permissions": narrowings[2],
        }),
        serde_json::json!({
            "permissions": narrowings[3],
        }),
        serde_json::json!({"permissions": narrowings[4]}),
        serde_json::json!({}),
        serde_json::json!({"pooled": {"id": "space-7", "number": 7}}),
        serde_json::json!({"forwarded": {"source": {"kind": "trigger", "name": "nightly"}}}),
        serde_json::json!({"forwarded": {"source": {"kind": "manual"}}}),
    ];
    (launches.into_iter())
        .map(|launch| serde_json::from_value(launch).unwrap())
        .collect()
}

/// `--permission` narrowings that together take every key and value, each
/// key both set and left out, for the pins of the records that nest one.
pub fn permission_narrowings() -> Vec<serde_json::Value> {
    vec![
        serde_json::json!({
            "admin": "deny", "api_writes": "direct", "ci_approve": "propose",
            "daemon": "deny", "decide": "deny", "issue_open": "direct",
            "issue_other_repositories": "deny", "skip_queue": "direct", "merge": "gate",
            "notifications": "direct", "pr_open": "propose", "pr_review": "propose",
            "push": "deny", "triggers": "deny", "user_holds": "propose", "read_any_space": "deny", "control_any_space": "propose",
        }),
        serde_json::json!({
            "issue_open": "gate", "issue_other_repositories": "gate", "merge": "propose",
            "push": "gate", "decide": "direct", "admin": "direct",
        }),
        serde_json::json!({
            "issue_other_repositories": "direct", "push": "direct", "pr_open": "direct",
        }),
        serde_json::json!({"issue_other_repositories": "propose", "push": "propose"}),
        serde_json::json!({"pr_open": "gate", "merge": "deny"}),
    ]
}

/// A pooled start of a new space `space`, numbered `number`, that the
/// machine `caller` sent at `priority` when it queued it at `queued_at`.
pub fn pooled_task(
    space: &str,
    number: u32,
    caller: &str,
    (priority, queued_at): (Option<crate::priority::Priority>, i64),
) -> crate::hub::pool::PooledTask {
    use crate::placement::snapshot::{Lifetime, Request};
    crate::hub::pool::PooledTask {
        space: space.to_owned().into(),
        number: number.into(),
        name: "pooled".parse().expect("a space name"),
        parent: None,
        repository: None,
        issues: Vec::new(),
        request: Request {
            origin: Some("example.com/owner/repo".into()),
            base: None,
            agent: None,
            lifetime: Lifetime::Lasting,
            caller: caller.to_owned().into(),
            parent: None,
            skipped: Vec::new(),
            origin_elsewhere: false,
        },
        priority,
        queued_at: crate::time::UnixTime::from_seconds(queued_at),
        work: crate::hub::pool::PooledWork::Start {
            launch: Box::default(),
            caller: crate::hub::routing::Vouched::User,
        },
        assignees: Vec::new(),
    }
}
