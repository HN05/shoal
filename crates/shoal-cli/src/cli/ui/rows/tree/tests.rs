use super::*;
use crate::cli::ui::rows::tests::{workspace, workspace_tree_rows};
use crate::state::WorkspaceState;
use shoal_protocol::space_state::{SpaceSnapshot, SpaceState};
use shoal_protocol::test_support::states;

#[test]
fn tree_rows_list_children_below_their_parent() {
    let plain = Palette::stdout(true);
    let mut workspaces = vec![
        workspace("a", "child", "child", WorkspaceState::Ready),
        workspace("a", "grandchild", "grandchild", WorkspaceState::Ready),
        workspace("a", "orphan", "orphan", WorkspaceState::Ready),
        workspace("a", "parent", "parent", WorkspaceState::Ready),
    ];
    let reference = |w: &Workspace| crate::model::SpaceRef {
        id: w.id.clone(),
        name: w.name.clone(),
        worktree: Some(crate::model::RefWorktree {
            branch: w.branch().cloned(),
        }),
    };
    workspaces[0].parent = Some(reference(&workspaces[3]));
    workspaces[1].parent = Some(reference(&workspaces[0]));
    // A parent left out of the list leaves its child at the top level.
    workspaces[2].parent = Some(crate::model::SpaceRef {
        id: "unlisted".into(),
        name: "unlisted".into(),
        worktree: Some(crate::model::RefWorktree {
            branch: Some("unlisted".into()),
        }),
    });
    let rows = workspace_tree_rows(&workspaces, &[], &Statuses::default(), &[], plain, None);
    let expected = [
        "○ s1  orphan ",
        "○ s1  parent ",
        "○ s1  └ child ",
        "○ s1    └ grandchild ",
    ];
    assert_eq!(rows.len(), expected.len());
    for (row, start) in rows.iter().zip(expected) {
        assert!(row.starts_with(start), "{row:?}");
    }
}

fn job_for(pull: &Workspace) -> Workspace {
    let mut job = workspace("a", "ci-rust-4", "unused", WorkspaceState::Ready);
    job.head = crate::model::Head::Commit(crate::model::StartingCommit {
        commit: "0123456789abcdef".into(),
        made_for: None,
    });
    job.parent = Some(crate::model::SpaceRef {
        id: SpaceId::system(),
        name: "system".into(),
        worktree: None,
    });
    job.usage = Some(crate::model::WorkspaceUsage {
        cpu_percent: Some(250.0),
        memory_bytes: 3 << 29,
        command_memory_bytes: 0,
        processes: 4,
    });
    job.job = Some(Box::new(
        serde_json::from_value(serde_json::json!({
            "job": {"handle": "h", "id": 4, "run": 1, "name": "rust", "labels": ["shoal"]},
            "run": {"url": "https://forge.example/team/repo/actions/runs/1", "workflow": "ci.yml", "commit": "abc", "trigger": {"pull": {"number": 12}}},
            "space_ids": [pull.id],
        }))
        .unwrap(),
    ));
    job
}

#[test]
fn a_ci_jobs_workspace_lists_under_the_workspace_its_run_links() {
    let plain = Palette::stdout(true);
    let pull = workspace("a", "pull", "pull", WorkspaceState::Ready);
    let job = job_for(&pull);
    let rows = workspace_tree_rows(&[job, pull], &[], &Statuses::default(), &[], plain, None);
    assert_eq!(rows.len(), 2);
    assert!(rows[0].starts_with("○ s1  pull "), "{rows:?}");
    assert!(rows[1].starts_with("○ s1  └ ci-rust-4 "), "{rows:?}");
    assert!(rows[1].contains("250% CPU, 1.5 GiB"), "{rows:?}");
    assert!(
        rows[1]
            .trim_end()
            .ends_with("CI job ci.yml / rust for pr12"),
        "{rows:?}"
    );
}

#[test]
fn a_ci_jobs_task_space_lists_under_the_workspace_its_run_links() {
    let plain = Palette::stdout(true);
    let pull = workspace("a", "pull", "pull", WorkspaceState::Ready);
    let worktree_job = job_for(&pull);
    let mut job = shoal_protocol::test_support::chat(
        "ci-lint-5",
        Some("a"),
        "chat",
        std::path::Path::new("/checkout"),
    );
    job.number = 5.into();
    (job.parent, job.usage, job.job) = (worktree_job.parent, worktree_job.usage, worktree_job.job);
    job.instead.task = Some(crate::model::SpaceTask::CiJob);
    let rows = workspace_tree_rows(&[pull], &[job], &Statuses::default(), &[], plain, None);
    assert_eq!(rows.len(), 2, "{rows:?}");
    assert!(rows[0].starts_with("○ s1  pull "), "{rows:?}");
    assert!(rows[1].starts_with("○ s5  └ ci-lint-5 "), "{rows:?}");
    assert!(rows[1].contains("250% CPU, 1.5 GiB"), "{rows:?}");
    assert!(
        rows[1]
            .trim_end()
            .ends_with("CI job ci.yml / rust for pr12"),
        "{rows:?}"
    );
}

#[test]
fn a_ci_jobs_workspace_lists_under_the_system_space_where_that_is_listed() {
    let plain = Palette::stdout(true);
    let pull = workspace("a", "pull", "pull", WorkspaceState::Ready);
    let job = job_for(&pull);
    let mut system = shoal_protocol::test_support::chat(
        SpaceId::SYSTEM,
        None,
        "system",
        std::path::Path::new("/root"),
    );
    (system.name, system.number, system.hidden) = ("system".into(), 0.into(), true);
    let rows = workspace_tree_rows(
        &[job, pull],
        &[system],
        &Statuses::default(),
        &[],
        plain,
        None,
    );
    // No number selects the system space.
    let system = rows.iter().position(|row| row.starts_with("○     system "));
    let job = rows.iter().position(|row| row.contains("└ ci-rust-4 "));
    assert!(
        system
            .zip(job)
            .is_some_and(|(system, job)| job == system + 1),
        "{rows:?}"
    );
}

#[test]
fn spaces_under_one_parent_list_by_status_then_number() {
    let plain = Palette::stdout(true);
    let numbered = |name: &str, number: u32, running: bool| Workspace {
        number: number.into(),
        space_state: match running {
            true => SpaceState::of(&states::running(None)),
            false => SpaceState::of(&SpaceSnapshot::workspace(WorkspaceState::Ready)),
        },
        ..workspace("a", name, name, WorkspaceState::Ready)
    };
    let mut child = numbered("child", 2, false);
    let parent = numbered("parent", 5, false);
    child.parent = Some(crate::model::SpaceRef {
        id: parent.id.clone(),
        name: parent.name.clone(),
        worktree: Some(crate::model::RefWorktree {
            branch: parent.branch().cloned(),
        }),
    });
    let mut workspaces = vec![
        numbered("idle", 3, false),
        child,
        parent,
        numbered("busy", 7, true),
        numbered("failed", 1, false),
        numbered("busy-first", 4, true),
    ];
    workspaces[4].state = WorkspaceState::Failed;
    workspaces[4].space_state = SpaceState::of(&SpaceSnapshot::workspace(WorkspaceState::Failed));
    let rows = workspace_tree_rows(&workspaces, &[], &Statuses::default(), &[], plain, None);
    let names: Vec<_> = (rows.iter())
        .map(|row| row.split("  ").nth(1).unwrap_or_default().trim())
        .collect();
    assert_eq!(
        names,
        ["busy-first", "busy", "failed", "idle", "parent", "└ child"]
    );
}

fn entry(name: &str, position: Option<usize>, workspace: Option<&SpaceId>) -> QueueEntry {
    serde_json::from_value(serde_json::json!({
        "id": name, "number": 1, "kind": "launch", "repository_id": "a", "name": name,
        "agent": "claude", "issue_title": "Add onboarding",
        "state": if position.is_some() { "queued" } else { "starting" },
        "position": position, "created_at": 0, "space_id": workspace,
    }))
    .expect("a queue entry")
}

#[test]
fn a_queued_agent_shows_as_its_workspaces_status_or_its_own_row() {
    let plain = Palette::stdout(true);
    let numbered = |name: &str, number: u32| Workspace {
        number: number.into(),
        ..workspace("a", name, name, WorkspaceState::Ready)
    };
    let mut runs = numbered("runs", 3);
    runs.space_state = SpaceState::of(&states::running(None));
    let workspaces = [numbered("waits", 2), numbered("idle", 1), runs];
    let mut after_update = entry("restore", Some(5), Some(&workspaces[0].id));
    after_update.wait = Some(crate::model::EntryWait::WaitsForUpdate);
    let statuses = Statuses {
        queued: vec![
            entry("new", Some(1), None),
            entry("in-waits", Some(2), Some(&workspaces[0].id)),
            entry("starts", None, None),
            entry("in-runs", Some(3), Some(&workspaces[2].id)),
            // A scoped caller lists only its own workspaces, but every entry.
            entry("elsewhere", Some(4), Some(&"unlisted".into())),
            after_update,
        ],
        ..Statuses::default()
    };
    let rows = workspace_tree_rows(&workspaces, &[], &statuses, &[], plain, None);
    assert_eq!(
        rows,
        [
            "◐ s3  runs       process running, queued (3)",
            "◌     starts     starting                                     Add onboarding",
            "○ s2  waits      queued (2); queued (5), waits for an update",
            "○     new        queued (1)                                   Add onboarding",
            "○     elsewhere  queued (4)                                   Add onboarding",
            "○ s1  idle       inactive",
        ]
    );
}

#[test]
fn rows_name_the_repository_when_they_span_several() {
    let plain = Palette::stdout(true);
    let mut other = entry("other", Some(1), None);
    other.repository_id = Some("b".into());
    let workspaces = [workspace("a", "local", "local", WorkspaceState::Ready)];
    let repositories = [("a".into(), "shoal".into()), ("b".into(), "docs".into())];
    let rows = |queued| {
        let statuses = Statuses {
            queued,
            ..Statuses::default()
        };
        workspace_tree_rows(&workspaces, &[], &statuses, &repositories, plain, None)
    };
    assert_eq!(
        rows(vec![other]),
        [
            "○     other  docs   queued (1)  Add onboarding",
            "○ s1  local  shoal  inactive",
        ]
    );
    assert_eq!(rows(Vec::new()), ["○ s1  local  inactive"]);
}

#[test]
fn another_machines_space_lists_below_its_parent_naming_its_machine() {
    let plain = Palette::stdout(true);
    let parent = workspace("a", "parent", "parent", WorkspaceState::Ready);
    let view: shoal_protocol::hub::directory::HubView = serde_json::from_value(serde_json::json!({
        "machine": "desk",
        "machines": [
            {"id": "desk", "number": 2, "kind": "machine", "name": "desk", "joined_at": 0,
             "connected": true, "hub": true},
            {"id": "laptop", "number": 3, "kind": "machine", "name": "laptop", "joined_at": 0,
             "last_seen": 0, "connected": false, "hub": false},
        ],
        "spaces": [
            {
                "machine": "laptop",
                "id": "remote",
                "number": 7,
                "name": "remote child",
                "status": "needs-input",
                "parent": parent.id,
                "running": "codex",
                "reported_at": 0,
            },
        ],
    }))
    .unwrap();
    let listing = Listing {
        workspaces: std::slice::from_ref(&parent),
        chats: &[],
        elsewhere: Some(Elsewhere {
            spaces: view.directory.spaces.iter().collect(),
            machines: Machines::new(&view),
        }),
    };
    let rows = space_tree_rows(listing, &Statuses::default(), &[], plain, None);
    assert_eq!(rows.len(), 2, "{rows:?}");
    assert!(
        rows[0].contains("parent") && rows[0].contains("desk"),
        "{rows:?}"
    );
    assert!(rows[1].contains("└ remote child"), "{rows:?}");
    // The hub last saw it, and the space shows as its machine reported it.
    assert!(rows[1].contains("laptop, seen"), "{rows:?}");
    assert!(rows[1].contains("needs input"), "{rows:?}");
    // Without a status line, it names the agent that runs there.
    assert!(rows[1].trim_end().ends_with("codex"), "{rows:?}");
}

#[test]
fn a_waiting_seed_build_shows_in_the_row_of_its_task_space() {
    let plain = Palette::stdout(true);
    let mut task = shoal_protocol::test_support::chat("task", Some("a"), "chat", "/a".as_ref());
    (task.number, task.name, task.hidden) = (9.into(), "seed build".into(), true);
    task.instead.task = Some(crate::model::SpaceTask::SeedBuild);
    let mut seed = entry("seed build", Some(1), Some(&task.id));
    seed.kind = crate::state::QueueKind::SeedBuild;
    let statuses = Statuses {
        queued: vec![seed],
        ..Statuses::default()
    };
    let rows = workspace_tree_rows(&[], &[task], &statuses, &[], plain, None);
    assert_eq!(rows.len(), 1, "{}", rows.join("\n"));
    assert!(rows[0].contains("9  seed build"), "{}", rows[0]);
    assert!(rows[0].contains("queued (1)"), "{}", rows[0]);
}

#[test]
fn a_waiting_ci_job_s_row_leads_with_its_hidden_space_s_number() {
    let plain = Palette::stdout(true);
    let mut job = entry("rust", Some(1), Some(&"job-space".into()));
    job.kind = crate::state::QueueKind::Job;
    let statuses = Statuses {
        queued: vec![job],
        numbers: crate::cli::ui::SpaceNumbers::from([("job-space".into(), 7.into())]),
        ..Statuses::default()
    };
    let rows = workspace_tree_rows(&[], &[], &statuses, &[], plain, None);
    assert_eq!(rows.len(), 1, "{}", rows.join("\n"));
    assert!(rows[0].contains("7  rust"), "{}", rows[0]);
}
