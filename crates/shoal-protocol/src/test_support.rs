use std::path::Path;

use crate::files::{AttachedFile, AttachedTo, Attacher, FileSource, KeptCopy};
use crate::model::{Completion, Space, Workspace};
use crate::progress::StepNumber;

pub mod agent_tiers;
pub mod command_stops;
pub mod end_causes;
pub mod generators;
pub mod pins;
pub mod pressure;
pub mod references;
pub mod states;

/// The record of the file `id`, named `name`, that another machine keeps.
pub fn elsewhere_file(id: i64, name: &str) -> AttachedFile {
    AttachedFile {
        id,
        space: AttachedTo {
            id: "w".into(),
            name: "audit".into(),
        },
        source: FileSource::Result,
        name: name.into(),
        title: None,
        copy: KeptCopy::Elsewhere {
            machine: "fedora".into(),
        },
        bytes: 1,
        created_at: crate::time::UnixTime::from_seconds(0),
        attached_by: Attacher::User,
        session: None,
        expires_at: None,
    }
}

pub fn step_number(number: usize) -> StepNumber {
    number.to_string().parse().unwrap()
}

pub fn workspace(id: &str, repository: &str, branch: &str, path: &Path) -> Workspace {
    serde_json::from_value(serde_json::json!({
        "id": id,
        "number": 1,
        "name": branch,
        "repository_id": repository,
        "space_state": {"presence": {"state": "ready"}, "agent": {"state": "none"}, "work": {"blocked": false}, "retention": []},
        "worktree_id": id, "workdir": {
            "kind": "worktree",
            "id": id, "branch": branch,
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

pub fn finish<W: crate::model::RepositoryPart>(space: &mut crate::model::Space<W>) {
    let completion = completion();
    space.space_state.work.done = Some(crate::space_state::Done {
        head: completion.head.clone(),
        cleanup: completion.cleanup,
        integrated: completion.integrated,
    });
    space.completion = Some(completion);
}

pub fn space(workspace: &Workspace) -> Space {
    Space::from(workspace.clone())
}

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
            "model": {"model": "sonnet"}, "labels": ["ios"],
            "permissions": narrowings[2],
        }),
        serde_json::json!({
            "permissions": narrowings[3],
        }),
        serde_json::json!({"permissions": narrowings[4]}),
        serde_json::json!({}),
        serde_json::json!({"pooled": {
            "id": "space-7", "number": 7, "edits": crate::hub::pool::BlockerEdits::default()
        }}),
        serde_json::json!({"forwarded": {"source": {"kind": "trigger", "name": "nightly", "firing": "nightly"}}}),
        serde_json::json!({"forwarded": {"source": {"kind": "manual"}}}),
    ];
    (launches.into_iter())
        .map(|launch| serde_json::from_value(launch).unwrap())
        .collect()
}

pub fn permission_narrowings() -> Vec<serde_json::Value> {
    vec![
        serde_json::json!({
            "admin": "deny", "api_writes": "direct", "ci_approve": "propose",
            "daemon": "deny", "decide": "deny", "issue_open": "direct",
            "issue_other_repositories": "deny", "skip_queue": "direct", "merge": "gate",
            "notifications": "direct", "pr_open": "propose", "pr_review": "propose",
            "push": "deny", "triggers": "deny", "skills": "propose", "labels": "propose", "read_any_space": "deny", "control_any_space": "propose",
            "agent_tool_calls": "gate", "read_store": "propose",
        }),
        serde_json::json!({
            "issue_open": "gate", "issue_other_repositories": "gate", "merge": "propose",
            "push": "gate", "decide": "direct", "admin": "direct", "agent_tool_calls": "propose",
            "read_store": "direct",
        }),
        serde_json::json!({
            "issue_other_repositories": "direct", "push": "direct", "pr_open": "direct",
            "agent_tool_calls": "direct",
        }),
        serde_json::json!({"issue_other_repositories": "propose", "push": "propose"}),
        serde_json::json!({"pr_open": "gate", "merge": "deny", "agent_tool_calls": "deny"}),
    ]
}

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
        parent: shoal_ids::space_ids::SpaceId::root(),
        repository: None,
        issues: Vec::new(),
        planning: None,
        request: Request {
            origin: Some(crate::repository::OriginKey::of("example.com/owner/repo")),
            base: None,
            agent: None,
            lifetime: Lifetime::Lasting,
            caller: caller.to_owned().into(),
            parent: None,
            skipped: Vec::new(),
            origin_elsewhere: false,
            caller_only: Vec::new(),
            holding: Vec::new(),
        },
        priority,
        queued_at: crate::time::UnixTime::from_seconds(queued_at),
        work: crate::hub::pool::PooledWork::Start {
            edits: Box::default(),
            launch: Box::default(),
            caller: crate::hub::routing::Vouched::User,
            asked_at_once: false,
        },
        assignees: Vec::new(),
    }
}
