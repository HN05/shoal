use super::*;
use crate::model::{EntryWait, HeldBy, Workspace};
use crate::time::UnixTime;
use crate::{forge::items::link::ItemKind, state::WorkspaceState};
use shoal_protocol::priority::Priority;
use shoal_protocol::space_state::SpaceState;
use shoal_protocol::test_support::states;

pub(super) fn workspace_tree_rows(
    workspaces: &[Workspace],
    without_worktree: &[Space],
    statuses: &Statuses,
    repositories: &[(String, String)],
    palette: Palette,
    width: Option<usize>,
) -> Vec<String> {
    let mut spaces = spaces(workspaces);
    spaces.extend_from_slice(without_worktree);
    let listing = Listing {
        spaces: &spaces,
        elsewhere: None,
    };
    space_tree_rows(listing, statuses, repositories, palette, width)
}

fn spaces(workspaces: &[Workspace]) -> Vec<Space> {
    workspaces.iter().cloned().map(Space::from).collect()
}

pub(super) fn workspace(
    repository: &str,
    name: &str,
    branch: &str,
    state: WorkspaceState,
) -> Workspace {
    Workspace {
        number: 1.into(),
        ..Workspace::new_record(
            repository.into(),
            name.into(),
            format!("/work/{name}").into(),
            crate::model::Head::Branch(branch.into()),
            state,
        )
    }
}

#[test]
fn queue_status_names_the_work_a_launch_waits_for() {
    let mut entry = QueueEntry {
        narrowing: Default::default(),
        mode: None,
        id: "entry".into(),
        kind: QueueKind::Launch,
        repository_id: Some("repo".into()),
        name: "ui".into(),
        agent: "claude".into(),
        issue_title: None,
        state: crate::state::QueueState::Queued,
        position: Some(2),
        created_at: UnixTime::from_seconds(0),
        space_id: None,
        execution: None,
        queued_by: None,
        blockers: Vec::new(),
        setup_hold: None,
        wait: None,
        job: None,
        command: None,
        estimate: None,
        rank: None,
        error: None,
    };
    assert_eq!(queue_status_cell(&entry, false).0, "queued, position 2");
    entry.wait = Some(held(HeldBy::Unestimated));
    assert_eq!(
        queue_status_cell(&entry, false).0,
        "queued, position 2, held by a waiting build ranked above it, since it has no estimate yet"
    );
    entry.wait = None;
    let margin = shoal_protocol::runs::Margin {
        memory: 1 << 30,
        errors: shoal_protocol::runs::EstimateSource::Repository,
    };
    entry.estimate = Some(shoal_protocol::runs::Estimate {
        memory: 3 << 30,
        source: shoal_protocol::runs::EstimateSource::Own,
        margin: Some(margin),
        duration: None,
    });
    assert_eq!(
        queue_status_cell(&entry, false).0,
        "queued, position 2, estimate 3.0 GiB: 2.0 GiB from its own runs, 1.0 GiB margin from the repository's errors"
    );
    entry.estimate = None;
    entry.blockers = vec!["api".into(), "https://forge.example/o/r/issues/7".into()];
    assert_eq!(
        queue_status_cell(&entry, false).0,
        "queued, position 2, blocked by api and https://forge.example/o/r/issues/7"
    );
    entry.blockers.clear();
    entry.state = crate::state::QueueState::Failed;
    entry.position = None;
    entry.error = Some("the place did not open".into());
    assert_eq!(
        queue_status_cell(&entry, false).0,
        "failed: the place did not open"
    );
    entry.state = crate::state::QueueState::Queued;
    entry.position = Some(2);
    entry.error = None;
    entry.mode = Some("review".into());
    let plain = Palette::stdout(true);
    assert_eq!(
        queue_rows(
            &[here(None, entry.clone())],
            &[],
            &[],
            &SpaceNumbers::new(),
            plain,
            false
        ),
        ["○ ui  review  queued, position 2"]
    );
    entry.mode = None;
    entry.rank = Some(QueueRank {
        priority: Priority::URGENT,
        priority_from: Some(InheritedRank {
            from: "7".into(),
            dependency: Dependency::Parent,
        }),
        tier: Tier::Finishing,
        tier_from: Some(InheritedRank {
            from: "12".into(),
            dependency: Dependency::Blocked,
        }),
        shared_areas: Vec::new(),
        last: None,
    });
    assert_eq!(
        queue_status_cell(&entry, false).0,
        "queued, position 2, priority urgent (from 7, its parent), finishing (from 12, blocked on this)"
    );
    let mut holder = entry.clone();
    let rank = holder.rank.as_mut().unwrap();
    rank.priority_from = Some(InheritedRank {
        from: "shoal run lint".into(),
        dependency: Dependency::Lock,
    });
    rank.tier_from = Some(InheritedRank {
        from: "shoal run test".into(),
        dependency: Dependency::Probe,
    });
    assert_eq!(
        queue_status_cell(&holder, false).0,
        "queued, position 2, priority urgent (from shoal run lint, blocked on a lock it holds), \
         finishing (from shoal run test, probing whether it waits on this)"
    );
    let rank = holder.rank.as_mut().unwrap();
    rank.priority_from = Some(InheritedRank {
        from: "shoal run release".into(),
        dependency: Dependency::Cache,
    });
    rank.tier_from = None;
    assert_eq!(
        queue_status_cell(&holder, false).0,
        "queued, position 2, priority urgent (from shoal run release, waiting for a cache it holds), \
         finishing"
    );
    let mut conflicting = entry.clone();
    let rank = conflicting.rank.as_mut().unwrap();
    rank.tier = Tier::Conflicting;
    rank.tier_from = None;
    assert!(
        queue_status_cell(&conflicting, false)
            .0
            .ends_with("priority urgent (from 7, its parent), conflicting"),
    );
    let mut candidate = conflicting.clone();
    candidate.rank.as_mut().unwrap().tier = Tier::Merging;
    assert!(
        queue_status_cell(&candidate, false)
            .0
            .ends_with("priority urgent (from 7, its parent), merging"),
    );
    let rank = entry.rank.as_mut().unwrap();
    rank.shared_areas = vec![
        SharedArea {
            area: "area/daemon".into(),
            spaces: vec!["12".into(), "15".into()],
        },
        SharedArea {
            area: "area/cli".into(),
            spaces: vec!["3".into()],
        },
    ];
    assert!(
        queue_status_cell(&entry, false)
            .0
            .ends_with("(from 12, blocked on this), sharing area/daemon: 12, 15; area/cli: 3"),
    );
    let mut seed = entry.clone();
    seed.rank.as_mut().unwrap().last = Some(Last::SeedBuild);
    assert_eq!(
        queue_status_cell(&seed, false).0,
        "queued, position 2, after every priority, as a seed build no waiting work needs"
    );
    entry.rank = None;
    entry.wait = Some(held(HeldBy::Memory {
        needed: 4 << 30,
        left: 3 << 29,
        whole_machine: false,
    }));
    assert_eq!(
        queue_status_cell(&entry, false).0,
        "queued, position 2, held by memory: needs 4.0 GiB, 1.5 GiB left"
    );
    entry.wait = Some(held(HeldBy::Cpu {
        busy: 97,
        level: 95,
    }));
    assert!(
        queue_status_cell(&entry, false)
            .0
            .ends_with("97% busy, 95% level")
    );
}

fn here(machine: Option<&str>, entry: QueueEntry) -> MachineEntry {
    MachineEntry {
        machine: machine.map(|name| shoal_protocol::hub::Machine {
            id: name.into(),
            name: name.into(),
        }),
        here: true,
        repository: None,
        entry,
    }
}

fn waiting(name: &str) -> QueueEntry {
    serde_json::from_value(serde_json::json!({
        "id": name,
        "kind": "launch",
        "repository_id": "repo",
        "name": name,
        "agent": "claude",
        "issue_title": null,
        "state": "queued",
        "position": 1,
        "created_at": 0,
        "space_id": null,
    }))
    .unwrap()
}

#[test]
fn queue_rows_name_the_machine_once_an_entry_waits_on_another() {
    let plain = Palette::stdout(true);
    let alone = [here(Some("laptop"), waiting("ui"))];
    let none = SpaceNumbers::new();
    assert_eq!(
        queue_rows(&alone, &[], &[], &none, plain, false),
        ["○ ui  queued, position 1"]
    );
    // Another machine's repository is named as that machine tells it.
    let away = MachineEntry {
        machine: Some(shoal_protocol::hub::Machine {
            id: "fedora".into(),
            name: "fedora".into(),
        }),
        here: false,
        repository: Some(shoal_protocol::hub::directory::RepositoryOrigin {
            origin: None,
            url: None,
            name: "shoal".into(),
        }),
        entry: waiting("api"),
    };
    let both = [here(Some("laptop"), waiting("ui")), away];
    assert_eq!(
        queue_rows(&both, &[], &[], &none, plain, false),
        [
            "○ ui   unknown repository  laptop  queued, position 1",
            "○ api  shoal               fedora  queued, position 1",
        ]
    );
}

#[test]
fn queue_rows_lead_with_the_number_of_their_space() {
    let plain = Palette::stdout(true);
    let mut numbered = waiting("ui");
    numbered.space_id = Some("ui-space".into());
    let mut unknown = waiting("api");
    unknown.space_id = Some("gone".into());
    let entries = [
        here(None, numbered),
        here(None, unknown),
        here(None, waiting("job")),
    ];
    let numbers = SpaceNumbers::from([("ui-space".into(), 12.into())]);
    assert_eq!(
        queue_rows(&entries, &[], &[], &numbers, plain, false),
        [
            "○ s12  ui   queued, position 1",
            "○      api  queued, position 1",
            "○      job  queued, position 1",
        ]
    );
}

#[test]
fn a_seed_build_s_row_leads_with_its_task_space_s_number() {
    let plain = Palette::stdout(true);
    let mut seed = waiting("seed build");
    seed.kind = QueueKind::SeedBuild;
    seed.space_id = Some("task".into());
    let numbers = SpaceNumbers::from([("task".into(), 9.into())]);
    let rows = queue_rows(&[here(None, seed)], &[], &[], &numbers, plain, false);
    assert_eq!(rows, ["○ s9  seed build  queued, position 1  Seed build"]);
}

#[test]
fn a_waiting_ci_job_s_row_leads_with_its_space_s_number() {
    let plain = Palette::stdout(true);
    let mut job = waiting("rust");
    job.kind = QueueKind::Job;
    job.space_id = Some("job".into());
    let numbers = SpaceNumbers::from([("job".into(), 7.into())]);
    let rows = queue_rows(&[here(None, job)], &[], &[], &numbers, plain, false);
    let row = rows.join("\n");
    assert!(row.starts_with("○ s7  rust"), "{row}");
}

#[test]
fn a_pooled_ci_job_lists_with_its_space_number_and_task() {
    let job = shoal_protocol::model::PooledEntry {
        blockers: Vec::new(),
        id: "job".to_owned().into(),
        number: 7.into(),
        name: "rust".parse().unwrap(),
        repository: None,
        task: Some(shoal_protocol::model::SpaceTask::CiJob),
    };
    let rows = queue_rows(
        &[],
        &[job],
        &[],
        &SpaceNumbers::default(),
        Palette::stdout(true),
        false,
    );
    assert_eq!(
        rows,
        ["○ s7  rust  pool  queued, waits for a machine with room  CI job"]
    );
}

#[test]
fn unreachable_queues_name_their_machine_and_why() {
    let queues = Queues {
        unreachable: vec![crate::model::UnreachableQueue {
            machine: shoal_protocol::hub::Machine {
                id: "mac".into(),
                name: "mac".into(),
            },
            error: "machine mac is offline (never connected)".into(),
        }],
        hub_unreachable: Some("connection refused".into()),
        ..Queues::default()
    };
    assert_eq!(
        unreachable_queue_lines(&queues),
        [
            "mac: unreachable: machine mac is offline (never connected)",
            "Other machines: the hub cannot be asked: connection refused",
        ]
    );
}

#[test]
fn a_pooled_start_lists_in_the_queue_s_table_with_the_pool_as_its_machine() {
    let plain = Palette::stdout(true);
    let pooled = shoal_protocol::model::PooledEntry {
        blockers: Vec::new(),
        id: "pooled".to_owned().into(),
        number: 7.into(),
        name: "docs".parse().unwrap(),
        repository: None,
        task: None,
    };
    let mut numbered = waiting("ui");
    numbered.space_id = Some("ui-space".into());
    let numbers = SpaceNumbers::from([("ui-space".into(), 12.into())]);
    assert_eq!(
        queue_rows(
            &[here(Some("laptop"), numbered)],
            &[pooled],
            &[],
            &numbers,
            plain,
            false
        ),
        [
            "○ s12  ui    laptop  queued, position 1",
            "○ s7   docs  pool    queued, waits for a machine with room",
        ]
    );
}

#[test]
fn a_waiting_preparation_shows_what_its_agent_does_not() {
    let mut waiting = workspace("repo", "ui", "ui", WorkspaceState::Preparing);
    let status = ListStatus::of(&waiting);
    waiting.repository.worktree.preparation_waits = Some(crate::model::PreparationWait::Disk);
    let (label, _) = space_status_cell(&waiting.clone().into(), status, &[]);
    assert_eq!(label, "preparing, waiting for disk space");
    // The agent's entry names the blockers.
    let blocked_by = vec!["api".into()];
    waiting.repository.worktree.preparation_waits =
        Some(crate::model::PreparationWait::Blockers { blocked_by });
    let (label, _) = space_status_cell(&waiting.clone().into(), status, &[]);
    assert_eq!(label, "preparing");
}

#[test]
fn a_recorded_restart_shows_beside_the_status_until_it_happens() {
    let mut space = workspace("repo", "ui", "ui", WorkspaceState::Ready);
    let status = ListStatus::of(&space);
    let (plain, _) = space_status_cell(&space.clone().into(), status, &[]);
    let restart = AgentRestart::default();
    space.restart = Some(restart.clone());
    let (label, _) = space_status_cell(&space.clone().into(), status, &[]);
    assert_eq!(label, format!("{plain}, {}", restart_label(&restart)));
}

#[test]
fn a_sequential_restart_says_that_it_waits_for_its_place_too() {
    let label = |now, sequential| {
        restart_label(&AgentRestart {
            now,
            sequential,
            ..AgentRestart::default()
        })
    };
    assert_eq!(label(false, false), "restarts once its turn ends");
    assert_eq!(label(false, true), "restarts in turn once it is idle");
    assert_eq!(label(true, true), "restarts in turn");
}

#[test]
fn queue_status_names_a_restore_that_waits_for_an_update() {
    let mut entry = QueueEntry {
        narrowing: Default::default(),
        mode: None,
        id: "entry".into(),
        kind: QueueKind::Restore,
        repository_id: Some("repo".into()),
        name: "ui".into(),
        agent: "claude".into(),
        issue_title: None,
        state: crate::state::QueueState::Queued,
        position: Some(1),
        created_at: UnixTime::from_seconds(0),
        space_id: Some("ui".into()),
        execution: Some("execution".into()),
        queued_by: None,
        blockers: Vec::new(),
        setup_hold: None,
        wait: Some(EntryWait::WaitsForUpdate),
        job: None,
        command: None,
        estimate: None,
        rank: None,
        error: None,
    };
    assert_eq!(
        queue_status_cell(&entry, false).0,
        "queued, position 1, waits for an update"
    );
    entry.state = crate::state::QueueState::Starting;
    entry.position = None;
    let cell = queue_status_cell(&entry, false).0;
    assert!(!cell.contains("update"), "{cell}");
}

#[test]
fn usage_shows_cpu_once_measured_and_memory_in_binary_units() {
    let usage = |cpu_percent, memory_bytes| WorkspaceUsage {
        cpu_percent,
        memory_bytes,
        command_memory_bytes: 0,
        processes: 3,
    };
    assert_eq!(usage_label(&usage(None, 640 << 20)), "640 MiB");
    assert_eq!(
        usage_label(&usage(Some(212.4), 3 << 29)),
        "212% CPU, 1.5 GiB"
    );
    let plain = Palette::stdout(true);
    let mut workspaces = vec![
        workspace("a", "busy", "busy", WorkspaceState::Ready),
        workspace("a", "quiet", "quiet", WorkspaceState::Ready),
    ];
    workspaces[0].usage = Some(usage(Some(50.0), 1 << 20));
    workspaces[0].links.issues = vec![issue("Title")];
    workspaces[1].links.issues = vec![issue("Title")];
    let rows = workspace_tree_rows(&workspaces, &[], &Statuses::default(), &[], plain, None);
    assert_eq!(
        rows,
        [
            "○ s1  busy   inactive  50% CPU, 1 MiB  Title",
            "○ s1  quiet  inactive                  Title",
        ]
    );
}

#[test]
fn width_limits_cut_one_column_and_keep_the_rest_aligned() {
    let plain = Palette::stdout(true);
    let cell = |text: &str| (text.to_owned(), None);
    let rows = || {
        vec![
            [
                cell("question"),
                cell("Which database should the cache use?"),
                cell("SQLite"),
            ],
            [cell("ready"), cell("pr12"), cell("")],
        ]
    };
    let limit = |width| Some(WidthLimit { column: 1, width });
    assert_eq!(
        aligned_to(rows(), plain, limit(60)),
        aligned(rows(), plain),
        "rows that fit stay whole"
    );
    assert_eq!(
        aligned_to(rows(), plain, limit(40)),
        ["question  Which database should…  SQLite", "ready     pr12",]
    );
    // However narrow the limit, the column keeps a few characters.
    assert_eq!(
        aligned_to(rows(), plain, limit(10))[0],
        "question  Which datab…  SQLite"
    );
}

#[test]
fn wide_characters_take_two_columns_of_their_cell() {
    let plain = Palette::stdout(true);
    let cell = |text: &str| (text.to_owned(), None);
    let rows = || {
        vec![
            [cell("漢字のタイトル"), cell("open")],
            [cell("ascii"), cell("draft")],
        ]
    };
    assert_eq!(
        aligned(rows(), plain),
        ["漢字のタイトル  open", "ascii           draft"]
    );
    let limit = Some(WidthLimit {
        column: 0,
        width: 12,
    });
    assert_eq!(
        aligned_to(rows(), plain, limit),
        ["漢字のタイ…   open", "ascii         draft"]
    );
}

#[test]
fn wrapped_items_fill_lines_up_to_the_width() {
    let items: Vec<String> = ["enter: cd", "tab: next view", "ctrl-d: delete"]
        .map(String::from)
        .into();
    assert_eq!(
        wrapped(&items, "   ", None),
        "enter: cd   tab: next view   ctrl-d: delete"
    );
    assert_eq!(
        wrapped(&items, "   ", Some(26)),
        "enter: cd   tab: next view\nctrl-d: delete"
    );
    // An item wider than the limit gets a line of its own.
    assert_eq!(
        wrapped(&items, "   ", Some(5)),
        "enter: cd\ntab: next view\nctrl-d: delete"
    );
}

#[test]
fn mark_labels_name_the_marked_item() {
    let mark = |kind, url: Option<&str>| ReviewMark {
        kind,
        url: url.map(|url| url.parse().unwrap()),
        created_at: UnixTime::from_seconds(0),
        warnings: Vec::new(),
    };
    let pr = mark(Some(ItemKind::Pr), Some("https://example.com/o/r/pulls/12"));
    let issue = mark(
        Some(ItemKind::Issue),
        Some("https://example.com/o/r/issues/3"),
    );
    assert_eq!(mark_label(&pr), "pr12");
    assert_eq!(mark_label(&issue), "i3");
    assert_eq!(mark_label(&mark(None, None)), "workspace");
}

#[test]
fn space_rows_align_status_and_titles() {
    let plain = Palette::stdout(true);
    let mut workspaces = vec![
        workspace("a", "fix-login", "fix-login", WorkspaceState::Ready),
        workspace("a", "x", "feature/x", WorkspaceState::Failed),
        workspace("a", "new", "new", WorkspaceState::Preparing),
        workspace("a", "busy", "busy", WorkspaceState::Ready),
        workspace("a", "review", "review", WorkspaceState::Ready),
        workspace("a", "quiet", "quiet", WorkspaceState::Ready),
    ];
    let state = |turn| SpaceState::of(&states::running(turn));
    workspaces[0].space_state = SpaceState::of(&states::stopped());
    workspaces[3].space_state = state(None);
    workspaces[3].links.issues = vec![issue("Refine the list view")];
    let mark = || crate::model::ReviewMark {
        kind: None,
        url: None,
        created_at: UnixTime::from_seconds(0),
        warnings: Vec::new(),
    };
    workspaces[4].space_state = state(None);
    workspaces[4].review = vec![mark()];
    // Needing input outranks completion, which outranks a working agent,
    // which outranks a current mark, which outranks other turn states.
    workspaces.extend([
        workspace("a", "asking", "asking", WorkspaceState::Ready),
        workspace("a", "marked", "marked", WorkspaceState::Ready),
        workspace("a", "agent", "agent", WorkspaceState::Ready),
        workspace("a", "done", "done", WorkspaceState::Ready),
        workspace("a", "follow-up", "follow-up", WorkspaceState::Ready),
    ]);
    workspaces[6].review = vec![mark()];
    workspaces[6].space_state = state(Some(AgentState::Waiting));
    workspaces[7].review = vec![mark()];
    workspaces[7].space_state = state(Some(AgentState::Working));
    workspaces[8].space_state = state(Some(AgentState::Idle));
    workspaces[9].review = vec![mark()];
    workspaces[9].space_state =
        SpaceState::of(&states::done(states::running(Some(AgentState::Idle))));
    workspaces[10].space_state =
        SpaceState::of(&states::done(states::running(Some(AgentState::Waiting))));
    for (number, workspace) in (1..).zip(&mut workspaces) {
        workspace.number = number.into();
    }
    assert_eq!(
        space_rows(
            &spaces(&workspaces),
            &[("a".into(), "shoal".into())],
            &Statuses::default(),
            plain,
            None,
        ),
        [
            "● s1   fix-login  stopped",
            "✗ s2   x          failed",
            "◌ s3   new        preparing",
            "◐ s4   busy       process running  Refine the list view",
            "● s5   review     ready",
            "○ s6   quiet      inactive",
            "● s7   asking     needs input",
            "◐ s8   marked     working",
            "○ s9   agent      waiting",
            "○ s10  done       finished",
            "● s11  follow-up  needs input",
        ]
    );
    let repositories = [("a".into(), "shoal".into()), ("b".into(), "app".into())];
    let workspaces = [
        workspace("a", "fix-login", "fix-login", WorkspaceState::Ready),
        workspace("b", "y", "y", WorkspaceState::Ready),
    ];
    assert_eq!(
        space_rows(
            &spaces(&workspaces),
            &repositories,
            &Statuses::default(),
            plain,
            None
        ),
        [
            "○ s1  fix-login  shoal  inactive",
            "○ s1  y          app    inactive"
        ]
    );
}

fn issue(title: &str) -> crate::model::LinkedItem {
    crate::model::LinkedItem {
        url: "https://forge.example/team/repo/issues/1".parse().unwrap(),
        title: Some(title.into()),
    }
}

fn repository(id: &str, source: &str) -> Repository {
    Repository {
        id: id.into(),
        number: 1.into(),
        path: source.into(),
        source: source.into(),
        last_used: 0,
        name: None,
        workspaces_dir: "/tmp/shoal/repo".into(),
        contribution: false,
        shared_url: None,
        origin: None,
    }
}

#[tokio::test]
async fn repository_choices_name_distinct_repositories_without_reading_remotes() {
    let reads = std::sync::Mutex::new(Vec::new());
    let entries = repository_entries(
        vec![
            repository("a", "/work/shoal"),
            repository("b", "git@example.com:me/app.git"),
        ],
        async |path: &Path| {
            reads.lock().unwrap().push(path.to_owned());
            Ok(None)
        },
    )
    .await;
    assert_eq!(
        entries,
        [("a".into(), "shoal".into()), ("b".into(), "app".into())]
    );
    assert!(reads.lock().unwrap().is_empty());
}

#[tokio::test]
async fn repository_choices_tell_shared_names_apart_by_their_origins_host() {
    let entries = repository_entries(
        vec![
            repository("a", "/work/shoal"),
            repository("b", "/forks/shoal"),
        ],
        async |path: &Path| {
            Ok(Some(match path.to_str() {
                Some("/work/shoal") => "git@example.com:me/shoal.git".into(),
                _ => "https://forge.test/me/shoal.git".into(),
            }))
        },
    )
    .await;
    assert_eq!(
        entries,
        [
            ("a".into(), "shoal (example.com)".into()),
            ("b".into(), "shoal (forge.test)".into())
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn repository_choices_label_unreadable_origins_by_their_recorded_source() {
    let started = tokio::time::Instant::now();
    let entries = repository_entries(
        vec![
            repository("a", "/work/shoal"),
            repository("b", "/stalled/shoal"),
            repository("c", "/missing/shoal"),
        ],
        async |path: &Path| match path.to_str() {
            Some("/stalled/shoal") => std::future::pending().await,
            Some("/missing/shoal") => anyhow::bail!("not a Git checkout"),
            _ => Ok(None),
        },
    )
    .await;
    assert_eq!(
        entries,
        [
            ("a".into(), "shoal (local)  /work/shoal".into()),
            ("b".into(), "shoal (local)  /stalled/shoal".into()),
            ("c".into(), "shoal (local)  /missing/shoal".into())
        ]
    );
    // The reads run at once, so the picker waits for one limit, not one per read.
    assert_eq!(started.elapsed(), REMOTE_READ_LIMIT);
}

#[test]
fn a_chat_shows_its_agents_turn_state_with_its_marker() {
    let chat = |agent_state: serde_json::Value, running: bool| -> Space {
        let agent = match running {
            true => serde_json::json!({"state": "running", "turn": agent_state["state"]}),
            false => serde_json::json!({"state": "stopped"}),
        };
        serde_json::from_value(serde_json::json!({
            "space_state": {"presence": {"state": "ready"}, "agent": agent, "work": {"blocked": false}, "retention": []},
            "workdir": {"kind": "checkout", "path": "/repo"},
            "id": "c", "number": 4, "repository_id": "a", "name": "talk", "agent": "claude",
            "running": running, "started_at": 0, "agent_state": agent_state,
        }))
        .unwrap()
    };
    let plain = Palette::stdout(true);
    let row =
        |chat: Space| workspace_tree_rows(&[], &[chat], &Statuses::default(), &[], plain, None);
    let state = |state: &str| serde_json::json!({"state": state, "since": 0});
    let running = true;
    assert_eq!(
        row(chat(state("working"), running)),
        ["◐ s4  talk  working  claude"]
    );
    assert_eq!(
        row(chat(state("waiting"), running)),
        ["● s4  talk  needs input  claude"]
    );
    assert_eq!(
        row(chat(state("idle"), running)),
        ["○ s4  talk  waiting  claude"]
    );
    assert_eq!(
        row(chat(serde_json::Value::Null, false)),
        ["● s4  talk  stopped  claude"]
    );
}

#[test]
fn spaces_show_a_mode_other_than_their_usual_one() {
    let chat: Space = serde_json::from_value(serde_json::json!({
        "id": "c", "number": 4, "repository_id": "a", "name": "repo-plan-7", "agent": "claude",
        "mode": "plan", "running": true, "started_at": 0,
        "space_state": {"presence": {"state": "ready"}, "agent": {"state": "running"}, "work": {"blocked": false}, "retention": []},
        "workdir": {"kind": "checkout", "path": "/repo"},
    }))
    .unwrap();
    let mut worker = workspace("a", "worker", "worker", WorkspaceState::Ready);
    worker.mode = Some("worker".into());
    let mut orchestrate = workspace("a", "orchestrate", "orchestrate", WorkspaceState::Ready);
    orchestrate.mode = Some("orchestrate".into());
    let plain = Palette::stdout(true);
    let rows = workspace_tree_rows(
        &[worker.clone(), orchestrate],
        &[chat],
        &Statuses::default(),
        &[],
        plain,
        None,
    );
    assert_eq!(
        rows,
        [
            "◐ s4  repo-plan-7  plan         process running  claude",
            "○ s1  worker                    inactive",
            "○ s1  orchestrate  orchestrate  inactive",
        ]
    );
    // A column no row has a mode for is left out.
    assert_eq!(
        workspace_tree_rows(&[worker], &[], &Statuses::default(), &[], plain, None),
        ["○ s1  worker  inactive"]
    );
}

#[test]
fn rows_show_the_steps_done_and_the_status_line_in_place_of_the_title() {
    use shoal_protocol::progress::Step;
    let step = |name: &str, done| Step {
        name: name.into(),
        done,
        blockers: Vec::new(),
    };
    let mut working = workspace("a", "working", "working", WorkspaceState::Ready);
    working.links.issues = vec![issue("Fix the login timeout")];
    working.progress = Some(Progress {
        status: Some("Reproduced; the cause is the query limit".into()),
        steps: vec![
            step("Reproduce", true),
            step("Raise the query limit to thirty seconds or more", false),
        ],
        current: Some(shoal_protocol::test_support::step_number(2)),
        blockers: Vec::new(),
        updated_at: crate::time::UnixTime::EPOCH,
    });
    let mut planned = workspace("a", "planned", "planned", WorkspaceState::Ready);
    planned.links.issues = vec![issue("Add onboarding")];
    planned.progress = Some(Progress {
        status: None,
        steps: vec![step("Sketch", true)],
        current: None,
        blockers: Vec::new(),
        updated_at: crate::time::UnixTime::EPOCH,
    });
    let rows = workspace_tree_rows(
        &[working, planned],
        &[],
        &Statuses::default(),
        &[],
        Palette::stdout(true),
        None,
    );
    assert!(
        rows[0].ends_with(
            "1/2 Raise the query limit to thirty…  Reproduced; the cause is the query limit"
        ),
        "{rows:?}"
    );
    // A plan whose steps are all done shows only the count.
    let (start, end) = rows[1].split_once("1/1").unwrap();
    assert!(start.ends_with("  "), "{rows:?}");
    assert_eq!(end.trim_start(), "Add onboarding", "{rows:?}");
}

#[test]
fn an_agent_shoal_brings_back_shows_asleep_rather_than_stopped_or_queued() {
    let mut workspace = workspace("repo", "child", "child", WorkspaceState::Ready);
    // Its stop saved work, which comes back on its own.
    let mut snapshot = states::stopped();
    snapshot.agent.asleep = Some(crate::model::Asleep::new(
        shoal_protocol::agent_ends::EndCause::Pressure {
            load: shoal_protocol::agent_ends::Load::Memory,
            reading: None,
        },
        true,
    ));
    workspace.space_state = SpaceState::of(&snapshot);
    assert_eq!(ListStatus::of(&workspace), ListStatus::Asleep);
    let mut restore: QueueEntry = serde_json::from_value(serde_json::json!({
        "id": "entry", "kind": "restore", "repository_id": "repo", "name": "work",
        "agent": "claude", "issue_title": null, "state": "queued", "position": 1,
        "created_at": 0, "space_id": workspace.id,
    }))
    .unwrap();
    let statuses = |restore: &QueueEntry| Statuses {
        queued: vec![restore.clone()],
        ..Statuses::default()
    };
    assert_eq!(
        statuses(&restore).shown(&workspace.clone().into()),
        [ListStatus::Asleep]
    );
    restore.state = crate::state::QueueState::Starting;
    assert_eq!(
        statuses(&restore).of(&workspace.into()),
        ListStatus::Starting
    );
}

#[test]
fn a_task_space_lists_as_running_while_this_machine_runs_its_build() {
    let path = std::path::Path::new("/checkout");
    let mut task = shoal_protocol::test_support::chat("seed", Some("repo"), "chat", path);
    task.instead.task = Some(crate::model::SpaceTask::SeedBuild);
    let running = crate::model::RunningBuild {
        kind: crate::state::QueueKind::SeedBuild,
        repository_id: "repo".into(),
        space_id: "seed".into(),
        name: "seed".parse().unwrap(),
        runs: None,
        has_process: true,
        reservation: crate::model::Reservation {
            holds: shoal_protocol::byte_counts::ByteCount(0),
            reserves: shoal_protocol::byte_counts::ByteCount(0),
            predicted_from: None,
        },
        elsewhere: false,
        repository: None,
    };
    let statuses = Statuses {
        running: vec![running],
        ..Statuses::default()
    };

    assert_eq!(statuses.of(&task), ListStatus::ProcessRunning);
}

#[test]
fn durations_read_in_minutes_and_seconds() {
    assert_eq!(duration_label(std::time::Duration::from_secs(42)), "42s");
    assert_eq!(
        duration_label(std::time::Duration::from_secs(192)),
        "3m 12s"
    );
}

#[test]
fn an_asleep_agent_due_to_wake_shows_what_holds_its_restore() {
    let mut asleep =
        crate::model::Asleep::new(shoal_protocol::agent_ends::EndCause::IdleSleep, true);
    assert_eq!(
        asleep_label(&asleep, None),
        "idle while the user is away; wakes once an update arrives for it"
    );

    asleep.held = Some(HeldBy::MaxHeavyAgents);
    let label = asleep_label(&asleep, None);
    assert!(
        label.contains("An update arrived; held back: machine.max_heavy_agents"),
        "{label}"
    );

    asleep.between_turns = false;
    let label = asleep_label(&asleep, None);
    assert!(
        label.contains("due to wake, held by machine.max_heavy_agents"),
        "{label}"
    );
}

#[test]
fn the_list_shows_each_state() {
    let samples = shoal_protocol::test_support::states::samples();
    let statuses = Statuses {
        queued: (samples.iter())
            .filter_map(|sample| sample.queued.clone())
            .collect(),
        ..Statuses::default()
    };
    let spaces: Vec<_> = samples.iter().map(|sample| sample.space.clone()).collect();
    let repositories = [("repo".to_owned(), "repo".to_owned())];
    let rows = workspace_tree_rows(
        &[],
        &spaces,
        &statuses,
        &repositories,
        Palette::stdout(true),
        None,
    );
    assert_eq!(
        rows,
        [
            "◐ s4   working           working",
            "◐ s21  chat working      working",
            "◐ s14  process running   process running",
            "◐ s15  unconfirmed       process running",
            "◐ s16  parent working    parent working",
            "● s5   needs input       needs input",
            "● s24  chat needs input  needs input",
            "● s9   ready             ready",
            "● s22  chat ready        ready",
            "● s12  stopped           stopped",
            "● s25  chat stopped      stopped",
            "✗ s2   failed setup      failed",
            "◌ s20  starting          starting",
            "◌ s1   preparing         preparing",
            "◌ s3   removing          removing",
            "○ s19  queued            queued (1)",
            "○ s10  blocked           blocked",
            "○ s27  chat blocked      blocked",
            "○ s6   waiting           waiting",
            "○ s7   idle asleep       asleep",
            "○ s8   stopped asleep    asleep",
            "○ s28  chat asleep       asleep",
            "○ s17  parent idle       inactive",
            "○ s18  inactive          inactive",
            "○ s11  finished          finished",
            "○ s13  stopped done      finished",
            "○ s23  chat done         finished",
            "○ s26  chat finished     finished",
        ]
    );
}

fn held(held_by: HeldBy) -> EntryWait {
    EntryWait::Held {
        held_by,
        machine: None,
    }
}

#[test]
fn a_pooled_queue_row_names_all_removal_targets_and_reasons() {
    let mut task = shoal_protocol::test_support::pooled_task("waiting", 119, "desk", (None, 0));
    let shoal_protocol::hub::pool::PooledWork::Start { launch, edits, .. } = &mut task.work else {
        unreachable!()
    };
    let issue = "https://forge.example/team/app/issues/4630";
    let space = shoal_ids::space_ids::SpaceId::generate();
    launch.blockers = vec![issue.into(), space.to_string(), issue.into()];
    edits
        .reasons
        .insert(issue.into(), "Wait for the API".into());
    let pooled = PooledEntry {
        blockers: task.blockers(),
        id: task.space,
        number: task.number,
        name: task.name,
        repository: None,
        task: None,
    };
    let rows = queue_rows(
        &[],
        &[pooled],
        &[],
        &SpaceNumbers::default(),
        Palette::stdout(true),
        false,
    );
    let row = &rows[0];
    assert_eq!(row.matches(issue).count(), 1, "{row}");
    assert!(row.contains("Wait for the API"), "{row}");
    assert!(row.contains(space.as_str()), "{row}");
}
