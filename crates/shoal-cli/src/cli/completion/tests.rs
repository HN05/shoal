use std::{collections::HashMap, ffi::OsString, sync::Arc, time::Duration};

use anyhow::Result;
use clap::CommandFactory;
use clap_complete::engine::CompletionCandidate;

use super::{
    candidates::{
        LookupLimit, OwnFirst, acted_on, agents, coordination, current_space, files_space,
        launch_repository, leases, live, machines, offers_own_issues, own_space, repository,
        spaces::{STOPPED, offered, stopped_candidates},
    },
    decorate::{Completion, LeaseAction, Target, completion_of},
    settings::{layered_settings, running_triggers, space_targets, with_repository_triggers},
    typed::{RestoreAction, Typed, typed_acting, up_to_cursor},
    values::{Fixed, choice_candidates, permission_assignments},
};
use crate::time::UnixTime;
use crate::{
    config::{Config, repo::ConfigLayers},
    model::{Space, SpaceRef, Spaces, Workspace},
    protocol::{Operation, RemovalMethod},
};
use crate::{scoping::Scoping, workspace_context::WorkspaceContext};
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::{SpaceId, SpaceNumber};
use shoal_protocol::demos::Running;
use shoal_protocol::edits::Edit;
use shoal_protocol::files::AttachedFile;
use shoal_protocol::hub::Member;
use shoal_protocol::model::{Checkpoint, KeptBranch, LinkedItem, Offer, QueueEntry, SpaceLinks};
use shoal_protocol::progress::{Progress, RecordedBlocker};
use shoal_protocol::reviews::Review;
use shoal_protocol::saved::Saved;
use shoal_protocol::sim::SimulatorCatalog;
use shoal_protocol::space_names::SpaceSelector;
use shoal_protocol::space_state::SpaceState;

#[tokio::test(start_paused = true)]
async fn live_lookups_keep_the_interactive_budget() {
    let limit = LookupLimit::default();
    let started = tokio::time::Instant::now();
    let error = live(limit, std::future::pending::<Result<()>>())
        .await
        .unwrap_err();
    assert_eq!(started.elapsed(), Duration::from_millis(500));
    assert!(error.to_string().contains("timed out"), "{error}");
    assert_eq!(
        live(limit, async { Ok("candidate") }).await.unwrap(),
        "candidate"
    );
    assert_eq!(
        live::<()>(limit, async { anyhow::bail!("discovery failed") })
            .await
            .unwrap_err()
            .to_string(),
        "discovery failed"
    );
}

#[tokio::test(start_paused = true)]
async fn a_debug_build_waits_as_long_as_the_test_limit_says() {
    let limit = LookupLimit::of(Some("60000"), true);
    let started = tokio::time::Instant::now();
    live(limit, std::future::pending::<Result<()>>())
        .await
        .unwrap_err();
    assert_eq!(started.elapsed(), Duration::from_secs(60));
}

#[test]
fn only_a_debug_build_takes_a_valid_test_limit() {
    let default = LookupLimit::default();
    assert_eq!(LookupLimit::of(Some("60000"), false), default);
    assert_eq!(LookupLimit::of(Some("a minute"), true), default);
    assert_eq!(LookupLimit::of(None, true), default);
    assert_ne!(LookupLimit::of(Some("60000"), true), default);
}

#[test]
fn a_repositorys_own_agents_complete_as_agents() {
    let layers = ConfigLayers {
        worktree_file: crate::config::repo::parse(
            "[agents.profiles.repo-only]\ncommand = ['repo-agent']\n",
        )
        .unwrap(),
        ..Default::default()
    };
    let settings = layered_settings(&Config::default(), &layers);
    assert!(settings.agents.iter().any(|agent| agent == "repo-only"));
    assert_eq!(settings.launchers["repo-only"], ["repo-agent"]);
    // Agents are not commands.
    assert!(!settings.commands.contains_key("repo-only"));
    let global = layered_settings(&Config::default(), &ConfigLayers::default());
    assert!(!global.agents.iter().any(|agent| agent == "repo-only"));
}

#[test]
fn resume_completes_resumable_spaces_and_restore_removed_ones() {
    let live = |target| Some(Completion::Live(target));
    assert_eq!(
        completion_of("space", "", "resume"),
        live(Target::ResumeSpaces)
    );
    assert_eq!(
        completion_of("space", "", "restore"),
        live(Target::RemovedSpaces)
    );
    let chat = |name: &str, running| Space {
        narrowing: Default::default(),
        mode: Some("chat".into()),
        number: 1.into(),
        id: name.into(),
        repository: Some(crate::model::SpaceRepository::without_worktree(
            "repo".into(),
        )),
        name: name.into(),
        links: Default::default(),
        review: Vec::new(),
        agent_state: None,
        progress: None,
        sleep: None,
        wake_at: None,
        asleep: None,
        restart: None,
        parent: None,
        children: Vec::new(),
        accesses: Vec::new(),
        workdir: shoal_protocol::model::Workdir::Checkout {
            path: "/repo".into(),
        },
        agent: Some("claude".into()),
        started_at: UnixTime::from_seconds(0),
        tmp_dir: None,
        completion: None,
        labels: Default::default(),
        coordinator_state: None,
        disposable: false,
        hidden: false,
        space_state: SpaceState::of(&shoal_protocol::test_support::states::chat(running)),
        usage: None,
        job: None,
        instead: Default::default(),
    };
    let candidates = stopped_candidates(vec![chat("talk", false), chat("running", true)]);
    let offered: Vec<_> = candidates
        .iter()
        .map(|candidate| {
            (
                candidate.get_value().to_owned(),
                candidate.get_help().map(ToString::to_string),
            )
        })
        .collect();
    let help = format!("talk ({STOPPED})");
    assert_eq!(offered, [("s1".into(), Some(help))]);
}

#[test]
fn rm_completes_spaces() {
    let command = <crate::cli::Cli as clap::CommandFactory>::command();
    // Its arguments are deferred until the subcommand builds.
    let mut rm = command.find_subcommand("rm").unwrap().clone();
    rm.build();
    let positional = rm.get_positionals().next().unwrap();
    assert_eq!(
        completion_of(positional.get_id().as_str(), "", "rm"),
        Some(Completion::Live(Target::Spaces))
    );
}

#[test]
fn restore_completes_the_spaces_its_flags_act_on() {
    let target = |args: &[&str]| {
        let mut command = crate::cli::Cli::command();
        command.build();
        let matches = command
            .ignore_errors(true)
            .try_get_matches_from([&["shoal", "restore"][..], args].concat())
            .unwrap();
        let (_, restore) = matches.subcommand().unwrap();
        RestoreAction::of(restore).target()
    };
    assert_eq!(target(&[]), Target::RemovedSpaces);
    assert_eq!(target(&["--checkpoint"]), Target::Workspaces);
    assert_eq!(target(&["--discard-agent"]), Target::ResumeSpaces);
}

#[test]
fn a_line_names_the_request_its_command_sends_once_it_parses() {
    let acting = |line: &str| {
        let words: Vec<OsString> = line.split(' ').map(OsString::from).collect();
        typed_acting(&words).map(|acting| acting.operation())
    };
    // The word being completed is left out, so a partial number is no
    // space yet.
    assert!(matches!(
        acting("shoal stop --processes 1"),
        Some(Operation::Removal(RemovalMethod::StopProcesses { .. }))
    ));
    assert!(matches!(
        acting("shoal stop "),
        Some(Operation::Removal(RemovalMethod::StopSpace { .. }))
    ));
    // A lease is named before the line parses.
    assert!(acting("shoal acquire ").is_none());
    assert!(acting("shoal repo ls ").is_none());
}

#[test]
fn a_refused_space_completes_with_its_reason_and_a_lacking_one_not_at_all() {
    let shown = |offer: Option<Offer>| {
        let candidate = CompletionCandidate::new("3");
        let shown = offered(candidate, "fix".into(), offer.as_ref());
        shown.map(|candidate| candidate.get_help().map(ToString::to_string))
    };
    assert_eq!(shown(None), Some(None));
    assert_eq!(shown(Some(Offer::Accepted)), Some(None));
    let reason = "workspace s3 is preparing".to_owned();
    let refused = shown(Some(Offer::Refused { reason }));
    assert_eq!(refused, Some(Some("fix: workspace s3 is preparing".into())));
    assert_eq!(shown(Some(Offer::Lacking)), None);
}

/// The values `fixed` offers for `current`, with the settings `layers`
/// give over a default global config.
fn fixed_values(typed: Typed, fixed: Fixed, current: &str) -> Vec<String> {
    let _ = typed.settings.set(layered_settings(
        &Config::default(),
        &ConfigLayers::default(),
    ));
    (typed.fixed(fixed, current.as_ref()).iter())
        .map(|candidate| candidate.get_value().to_string_lossy().into_owned())
        .collect()
}

#[test]
fn priority_completes_its_names_and_not_its_numbers() {
    let priorities = |current| fixed_values(Typed::default(), Fixed::Priorities, current);
    assert_eq!(priorities(""), ["low", "normal", "urgent"]);
    assert_eq!(priorities("u"), ["urgent"]);
    assert_eq!(priorities("5"), Vec::<String>::new());
}

#[test]
fn a_permission_completes_its_key_then_that_keys_values() {
    let every = permission_assignments("", true);
    assert!(every.iter().all(|key| key.ends_with('=')), "{every:?}");
    assert!(every.contains(&"push=".to_owned()), "{every:?}");
    // Two keys still match, so neither is named yet.
    assert_eq!(
        permission_assignments("issue_o", true),
        ["issue_open=", "issue_other_repositories="]
    );
    // One key matches, so its values complete at once rather than a lone
    // `push=`, which the shell would follow with a space.
    let push = [
        "push=deny",
        "push=propose",
        "push=gate",
        "push=direct",
        "push=mode",
    ];
    assert_eq!(permission_assignments("pu", true), push);
    assert_eq!(permission_assignments("push=", true), push);
    assert_eq!(
        fixed_values(
            Typed::default(),
            Fixed::Permissions { drops: true },
            "push=p"
        ),
        ["push=propose"]
    );
    assert_eq!(
        permission_assignments("decide=", true),
        ["decide=deny", "decide=direct", "decide=mode"]
    );
    assert_eq!(
        permission_assignments("unknown=", true),
        Vec::<String>::new()
    );
}

#[test]
fn a_new_agents_permission_completes_no_value_to_drop() {
    assert_eq!(
        completion_for(&["start"], "permission"),
        Some(Completion::Fixed(Fixed::Permissions { drops: false }))
    );
    assert_eq!(
        completion_for(&["resume"], "permission"),
        Some(Completion::Fixed(Fixed::Permissions { drops: true }))
    );
    assert_eq!(
        permission_assignments("decide=", false),
        ["decide=deny", "decide=direct"]
    );
}

#[test]
fn config_keys_complete_each_option_and_each_configured_entry() {
    let layers = ConfigLayers {
        worktree_file: crate::config::repo::parse("[ports.web]\nport = 3000\n").unwrap(),
        ..Default::default()
    };
    let keys = layered_settings(&Config::default(), &layers).config_keys;
    for key in ["cleanup.grace_minutes", "ports.web"] {
        assert!(keys.iter().any(|known| known == key), "{key}: {keys:?}");
    }
    let unset = fixed_values(Typed::default(), Fixed::ConfigKeys, "cleanup.grace");
    assert_eq!(unset, ["cleanup.grace_minutes"]);
}

#[test]
fn config_edits_complete_machine_keys_even_when_the_file_omits_them() {
    for fixed in [Fixed::ConfigAssignments, Fixed::ConfigKeys] {
        let complete = |prefix| fixed_values(Typed::default(), fixed, prefix);
        assert_eq!(complete("machine.max_h"), ["machine.max_heavy_agents"]);
        assert_eq!(complete("machine.mem"), ["machine.memory_limit"]);
        assert_eq!(complete("machine.sou"), ["machine.sources"]);
        assert_eq!(complete("machine.same"), Vec::<String>::new());
    }
}

#[test]
fn repository_config_edits_omit_machine_keys() {
    let typed = Typed {
        repository: Some("other".into()),
        ..Default::default()
    };
    let keys = fixed_values(typed, Fixed::ConfigKeys, "machine.");
    assert_eq!(keys, Vec::<String>::new());
}

#[test]
fn config_set_completes_keys_and_not_values() {
    let set = |line: &str| {
        let words: Vec<OsString> = line.split(' ').map(OsString::from).collect();
        let typed = Typed::of(&crate::cli::Cli::command(), &words, Default::default());
        let typed = Arc::into_inner(typed).unwrap();
        fixed_values(typed, Fixed::ConfigAssignments, "cleanup.grace")
    };
    let key = ["cleanup.grace_minutes"];
    assert_eq!(set("shoal config set cleanup.grace"), key);
    assert_eq!(set("shoal config set merge.push true cleanup.grace"), key);
    assert_eq!(
        set("shoal config set merge.push cleanup.grace"),
        Vec::<String>::new()
    );
}

#[test]
fn config_keys_come_from_the_repository_repo_names() {
    let typed = |line: &str| {
        let words: Vec<OsString> = line.split(' ').map(OsString::from).collect();
        Typed::of(&crate::cli::Cli::command(), &words, Default::default())
    };
    let named = typed("shoal config unset --repo other ports.");
    let selector = named.repository_selector().unwrap();
    assert_eq!(
        selector.as_ref().map(|selector| selector.value()),
        Some("other")
    );
    let unnamed = typed("shoal config unset ports.");
    assert!(unnamed.repository_selector().unwrap().is_none());
}

#[test]
fn a_line_comment_completes_its_path_and_not_its_body() {
    for flag in ["line", "old-line"] {
        assert_eq!(
            completion_for(&["pr", "review"], flag),
            Some(Completion::PathThenText)
        );
    }
    let second = |line: &str, id: &str| {
        let words: Vec<OsString> = line.split(' ').map(OsString::from).collect();
        Typed::of(&crate::cli::Cli::command(), &words, Default::default())
            .completes_second_of_pair(id)
    };
    assert!(!second("shoal pr review --line src", "lines"));
    assert!(second("shoal pr review --line src/lib.rs:10 C", "lines"));
    assert!(!second(
        "shoal pr review --line src/lib.rs:10 body --line src",
        "lines"
    ));
    assert!(second(
        "shoal pr review --line a.rs:1 body --old-line b.rs:2 C",
        "old_lines"
    ));
}

#[test]
fn completion_within_a_line_reads_only_the_words_before_the_cursor() {
    let words: Vec<OsString> = "shoal config set cleanup.grace 5"
        .split(' ')
        .map(OsString::from)
        .collect();
    let env: crate::env::Environment = [("_CLAP_COMPLETE_INDEX", "3")].into_iter().collect();
    let words = up_to_cursor(words, &env);
    assert_eq!(words.last().unwrap(), "cleanup.grace");
    let typed = Typed::of(&crate::cli::Cli::command(), &words, env);
    let typed = Arc::into_inner(typed).unwrap();
    assert_eq!(
        fixed_values(typed, Fixed::ConfigAssignments, "cleanup.grace"),
        ["cleanup.grace_minutes"]
    );
    // Fish passes no index, and only the words before the cursor.
    let fish = up_to_cursor(vec!["shoal".into(), "v".into()], &Default::default());
    assert_eq!(fish, ["shoal", "v"]);
}

#[test]
fn effort_completes_the_typed_agents_efforts() {
    let words: Vec<OsString> = "shoal start --agent claude --effort m"
        .split(' ')
        .map(OsString::from)
        .collect();
    let typed = Arc::into_inner(Typed::of(
        &crate::cli::Cli::command(),
        &words,
        Default::default(),
    ))
    .unwrap();
    assert_eq!(typed.agent.as_deref(), Some("claude"));
    assert_eq!(fixed_values(typed, Fixed::Efforts, "m"), ["medium", "max"]);
}

/// The argument `flag`, by its long name or ID, of the command at `path`.
fn argument(path: &[&str], flag: &str) -> clap::Arg {
    let mut command = crate::cli::Cli::command();
    for name in path {
        command = command.find_subcommand(name).unwrap().clone();
        command.build();
    }
    (command.get_arguments())
        .find(|arg| arg.get_long() == Some(flag) || arg.get_id() == flag)
        .unwrap_or_else(|| panic!("{path:?} has no {flag}"))
        .clone()
}

fn completion_for(path: &[&str], flag: &str) -> Option<Completion> {
    let arg = argument(path, flag);
    let parent = path.len().checked_sub(2).map_or("", |at| path[at]);
    completion_of(arg.get_id().as_str(), parent, path.last().unwrap())
}

#[test]
fn ref_arguments_complete_refs_and_new_names_nothing() {
    let refs = Some(Completion::Live(Target::Refs));
    for (path, flag) in [
        (&["start"][..], "base"),
        (&["start"], "branch"),
        (&["worktree", "add"], "branch"),
        (&["worktree", "add"], "base"),
        (&["conflicts"], "target"),
    ] {
        assert_eq!(completion_for(path, flag), refs, "{path:?} {flag}");
    }
    assert_eq!(completion_for(&["branch", "create"], "branch"), None);
    assert_eq!(completion_for(&["branch", "rename"], "branch"), None);
}

#[test]
fn branch_name_arguments_complete_names_without_a_remote() {
    let branches = Some(Completion::Live(Target::Branches));
    for (path, flag) in [
        (&["ci", "ls"][..], "branch"),
        (&["ci", "run"], "branch"),
        (&["pr", "open"], "base"),
        (&["pr", "edit"], "base"),
        (&["branch", "delete"], "branches"),
        (&["branch", "base", "set"], "base"),
    ] {
        assert_eq!(completion_for(path, flag), branches, "{path:?} {flag}");
    }
}

#[test]
fn file_arguments_complete_paths() {
    use clap::ValueHint::FilePath;
    for (path, flag) in [
        (&["amend"][..], "attach"),
        (&["done"], "attach"),
        (&["files", "add"], "files"),
        (&["send"], "code"),
    ] {
        assert_eq!(
            argument(path, flag).get_value_hint(),
            FilePath,
            "{path:?} {flag}"
        );
    }
    // A pairing code shares the `code` ID but names no file.
    assert_ne!(
        argument(&["network", "join"], "code").get_value_hint(),
        FilePath
    );
}

#[test]
fn refs_and_branch_names_complete_from_the_current_repository() {
    let root = tempfile::tempdir().unwrap();
    let repo = shoal_core::test_support::repository(root.path(), "repo");
    let git = |args: &[&str]| shoal_core::test_support::git_with_identity(&repo, args);
    git(&["branch", "feature/login"]);
    git(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
    git(&["update-ref", "refs/remotes/origin/topic", "HEAD"]);
    git(&[
        "symbolic-ref",
        "refs/remotes/origin/HEAD",
        "refs/remotes/origin/main",
    ]);
    let typed = Typed {
        directory: Some(repo.clone()),
        ..Typed::default()
    };
    let offered = |target: Target, current: &str| {
        (typed.complete(target, current.as_ref()).iter())
            .map(|candidate| candidate.get_value().to_string_lossy().into_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(offered(Target::Refs, "feat"), ["feature/login"]);
    assert_eq!(
        offered(Target::Refs, ""),
        [
            "feature/login",
            "main",
            "origin/main",
            "origin/topic",
            "topic"
        ]
    );
    assert_eq!(
        offered(Target::Branches, ""),
        ["feature/login", "main", "topic"]
    );
}

#[test]
fn record_arguments_complete_their_records() {
    let live = |target| Some(Completion::Live(target));
    for (path, flag, target) in [
        (&["approvals"][..], "number", Target::ApprovalRequests),
        (
            &["approvals"],
            "duplicate-of-approval",
            Target::ApprovalRequests,
        ),
        (
            &["approvals", "withdraw"],
            "number",
            Target::ApprovalRequests,
        ),
        (&["edits"], "thread", Target::Threads),
        (&["edits", "claim"], "thread", Target::Threads),
        (&["diff"], "thread", Target::Threads),
        (&["diff"], "target", Target::Workspaces),
        (&["resolve"], "of", Target::Threads),
        (&["restore"], "parent", Target::Spaces),
        (&["absorb"], "into", Target::Spaces),
        (&["files", "add"], "from", Target::Spaces),
        (&["start"], "copy", Target::Workspaces),
        (&["cleanup", "spaces"], "spaces", Target::Spaces),
        (&["run"], "name", Target::Commands),
    ] {
        assert_eq!(completion_for(path, flag), live(target), "{path:?} {flag}");
    }
    // A trigger's name is no configured command.
    assert_ne!(
        completion_for(&["trigger", "run"], "name"),
        live(Target::Commands)
    );
}

#[test]
fn names_config_defines_complete_from_its_settings() {
    let global = Config::from_toml(
        "[machine.git_profiles.work]\nuser.email = 'work@example.invalid'\n\
         [machine.simulators.profiles.phone]\ndevice = 'iPhone 17'\nruntime = 'iOS 27'\n\
         [triggers.nightly]\non = 'timer'\nevery = '24h'\n",
    )
    .unwrap();
    let layers = ConfigLayers {
        worktree_file: crate::config::repo::parse(
            "[demos.web]\ncmd = ['npm', 'run', 'dev']\n\
             [triggers.triage]\non = 'timer'\nevery = '1h'\n",
        )
        .unwrap(),
        ..Default::default()
    };
    let offered = |fixed| {
        let typed = Typed::default();
        let _ = typed.settings.set(layered_settings(&global, &layers));
        (typed.fixed(fixed, "".as_ref()).iter())
            .map(|candidate| candidate.get_value().to_string_lossy().into_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(offered(Fixed::GitProfiles), ["work"]);
    assert_eq!(offered(Fixed::SimulatorProfiles), ["phone"]);
    assert_eq!(offered(Fixed::Demos), ["web"]);
    // The global config's triggers, and the repository's.
    assert_eq!(offered(Fixed::Triggers), ["nightly", "triage"]);
}

#[test]
fn config_arguments_complete_what_config_defines() {
    let fixed = |fixed| Some(Completion::Fixed(fixed));
    for (path, flag, values) in [
        (&["convert"][..], "mode", Fixed::Modes),
        (&["convert"], "agent", Fixed::Agents),
        (&["start"], "git-profile", Fixed::GitProfiles),
        (&["acquire"], "profile", Fixed::SimulatorProfiles),
        (&["demo", "start"], "name", Fixed::Demos),
        (&["trigger", "run"], "name", Fixed::Triggers),
        (&["trigger", "pause"], "name", Fixed::Triggers),
    ] {
        assert_eq!(completion_for(path, flag), fixed(values), "{path:?} {flag}");
    }
}

fn shown(candidates: Vec<CompletionCandidate>) -> Vec<(String, Option<String>)> {
    (candidates.into_iter())
        .map(|candidate| {
            let value = candidate.get_value().to_string_lossy().into_owned();
            (value, candidate.get_help().map(ToString::to_string))
        })
        .collect()
}

fn described(value: &str, help: &str) -> (String, Option<String>) {
    (value.into(), Some(help.into()))
}

fn record<T: serde::de::DeserializeOwned>(value: serde_json::Value) -> T {
    serde_json::from_value(value).unwrap()
}

#[test]
fn record_flags_complete_their_records() {
    let live = |target| Some(Completion::Live(target));
    for (path, flag, target) in [
        (&["edits", "claim"][..], "edits", Target::Edits),
        (&["edits", "unclaim"], "edits", Target::Edits),
        (&["thread", "add"], "edits", Target::Edits),
        (&["send"], "edits", Target::Edits),
        (&["review", "cancel"], "review", Target::Reviews),
        (&["review", "publish"], "review", Target::UnpublishedReviews),
        (&["start"], "issue", Target::LinkedIssues),
        (&["worktree", "add"], "issue", Target::LinkedIssues),
        (&["queue", "start"], "entry", Target::QueueEntries),
        (&["queue", "cancel"], "entry", Target::QueueEntries),
        (&["restore"], "checkpoint", Target::Checkpoints),
        (&["start"], "checkpoint", Target::Checkpoints),
        (&["move"], "checkpoint", Target::Checkpoints),
        (&["demo", "open"], "name", Target::RunningDemos),
        (&["demo", "stop"], "name", Target::RunningDemos),
        (&["demo", "start"], "port", Target::Ports),
        (&["resume"], "machine", Target::Machines),
        (&["start"], "machine", Target::Machines),
        (&["move"], "machine", Target::Machines),
        (&["network", "revoke"], "target", Target::Machines),
        (&["acquire"], "lease", Target::Leases(LeaseAction::Acquire)),
        (&["release"], "lease", Target::Leases(LeaseAction::Release)),
        (&["acquire"], "member", Target::Members),
        (&["release"], "name", Target::ResourceNames),
        (&["acquire"], "runtime", Target::SimulatorRuntimes),
        (&["acquire"], "device", Target::SimulatorDevices),
        (&["cleanup", "branches"], "names", Target::KeptBranches),
    ] {
        assert_eq!(completion_for(path, flag), live(target), "{path:?} {flag}");
    }
}

#[test]
fn an_edit_completes_with_who_made_it_and_where() {
    let edit: Edit = record(serde_json::json!({
        "number": 12,
        "space": {"id": "space", "number": 3},
        "author": "mixed",
        "kind": "text",
        "made_at": 0,
        "original": {"path": "src/a.rs", "lines": {"start": 3, "end": 5}},
        "latest": {"path": "src/a.rs", "lines": {"start": 3, "end": 5}},
        "state": "unchanged",
        "added": 2,
        "removed": 0,
    }));
    let help = format!("mixed {}", edit.latest);
    assert_eq!(
        shown(coordination::edit_candidates(&[edit])),
        [described("12", &help)]
    );
}

#[test]
fn only_a_review_yet_to_end_completes() {
    let review = |id: i64, state: &str| -> Review {
        record(serde_json::json!({
            "id": id, "number": id - 2,
            "workspace_id": "space",
            "workspace": "fix-login",
            "workspace_number": 3,
            "target": {"kind": "workspace"},
            "author": {"by": "user"},
            "state": state,
            "created_at": 0,
        }))
    };
    let reviews = [review(4, "pending"), review(5, "finished")];
    assert_eq!(
        shown(coordination::review_candidates(&reviews)),
        [described("s3/review2", "fix-login (pending)")]
    );
}

#[test]
fn only_a_finished_review_yet_to_be_published_completes_for_publishing() {
    let review = |id: i64, state: &str, published: serde_json::Value| -> Review {
        record(serde_json::json!({
            "id": id, "number": id - 2,
            "workspace_id": "space",
            "workspace": "fix-login",
            "workspace_number": 3,
            "target": {"kind": "workspace"},
            "author": {"by": "user"},
            "state": state,
            "created_at": 0,
            "published": published,
        }))
    };
    let url = "https://forge.example/team/repo/pulls/4";
    let reviews = [
        review(4, "pending", serde_json::Value::Null),
        review(
            5,
            "finished",
            serde_json::json!({"publication": "published", "url": url}),
        ),
        review(
            6,
            "finished",
            serde_json::json!({"publication": "failed", "error": "no"}),
        ),
        review(7, "finished", serde_json::Value::Null),
    ];
    assert_eq!(
        shown(coordination::unpublished_review_candidates(&reviews)),
        [
            described("s3/review4", "fix-login"),
            described("s3/review5", "fix-login")
        ]
    );
}

#[test]
fn a_spaces_linked_issues_complete_by_number_with_their_titles() {
    let item = |kind: &str, url: &str, title: Option<&str>| -> LinkedItem {
        record(serde_json::json!({"kind": kind, "url": url, "title": title}))
    };
    let links = SpaceLinks {
        issues: vec![item(
            "issue",
            "https://github.com/o/r/issues/42",
            Some("Fix login"),
        )],
        related: vec![
            item("issue", "https://github.com/o/r/issues/7", None),
            item("pr", "https://github.com/o/r/pull/9", Some("A PR")),
        ],
        ..Default::default()
    };
    assert_eq!(
        shown(coordination::linked_issue_candidates(&links)),
        [
            described("42", "Fix login"),
            described("7", "https://github.com/o/r/issues/7"),
        ]
    );
}

#[test]
fn a_queue_entry_completes_by_its_agents_space_else_its_id() {
    let entry = |id: &str, kind: &str, space: Option<&str>| -> QueueEntry {
        record(serde_json::json!({
            "id": id,
            "kind": kind,
            "repository_id": "repo",
            "name": "Fix login",
            "agent": "claude",
            "issue_title": null,
            "state": "queued",
            "position": 1,
            "created_at": 0,
            "space_id": space,
        }))
    };
    let entries = [
        entry("launch", "launch", Some("listed")),
        entry("unlisted", "launch", Some("elsewhere")),
        entry("oneshot:1", "command", Some("listed")),
    ];
    let numbers = HashMap::from([(SpaceId::from("listed"), SpaceNumber::from(3))]);
    assert_eq!(
        shown(agents::queue_entry_candidates(&entries, &numbers)),
        [
            described("s3", "Fix login (queued)"),
            described("unlisted", "Fix login (queued)"),
            described("oneshot:1", "Fix login (queued)"),
        ]
    );
}

#[test]
fn a_launch_blocker_completes_spaces_by_id_and_queued_agents() {
    let live = |target| Some(Completion::Live(target));
    assert_eq!(
        completion_for(&["start"], "add-blocker"),
        live(Target::BlockingWork)
    );
    let space = |id: &str, repository: &str| {
        let path = std::path::Path::new("/work").join(id);
        let workspace = shoal_protocol::test_support::workspace(id, repository, id, &path);
        shoal_protocol::test_support::space(&workspace)
    };
    let spaces = Spaces(vec![space("fix", "repo"), space("other", "elsewhere")]);
    // The daemon decides a launch's repository, so every space is offered.
    let every = shown(coordination::blocking_space_candidates(&spaces));
    assert_eq!(
        every,
        [described("fix", "s1 fix"), described("other", "s1 other")]
    );
    let entry = |id: &str, kind: &str| -> QueueEntry {
        record(serde_json::json!({
            "id": id,
            "kind": kind,
            "repository_id": "repo",
            "name": "Fix login",
            "agent": "claude",
            "issue_title": null,
            "state": "queued",
            "position": 1,
            "created_at": 0,
        }))
    };
    let entries = [
        entry("launch", "launch"),
        entry("restore", "restore"),
        entry("oneshot:1", "command"),
    ];
    assert_eq!(
        shown(coordination::queued_agent_candidates(&entries)),
        [described("launch", "Fix login (queued)")]
    );
}

#[test]
fn a_saved_execution_completes_by_its_id_with_what_it_is() {
    assert_eq!(
        completion_for(&["resume"], "execution"),
        Some(Completion::Live(Target::SavedExecutions))
    );
    assert_eq!(
        completion_for(&["restore"], "execution"),
        Some(Completion::Live(Target::DiscardableExecutions))
    );
    let session = |id: &str| {
        serde_json::json!({
            "id": id,
            "agent": "claude",
            "stopped_at": null,
            "cause": null,
            "idle": true,
            "waits_in_wrapper": id == "waiting",
            "origin": null,
        })
    };
    let saved: Saved = record(serde_json::json!({
        "agents": [session("stopped")],
        "sessions": [session("exited")],
        "commands": [{"id": "build", "argv": ["cargo", "build"]}],
    }));
    assert_eq!(
        shown(agents::saved_execution_candidates(&saved)),
        [
            described("stopped", "claude (stopped)"),
            described("exited", "claude (last session)"),
            described("build", "cargo build (stopped command)"),
        ]
    );
    // A discard leaves an agent a wrapper waits to restore.
    let waiting: Saved = record(serde_json::json!({
        "agents": [session("stopped"), session("waiting")],
        "sessions": [],
        "commands": [],
    }));
    let offered = |target| {
        let saved = agents::offered_executions(waiting.clone(), target);
        shown(agents::saved_execution_candidates(&saved)).len()
    };
    assert_eq!(offered(Target::SavedExecutions), 2);
    assert_eq!(offered(Target::DiscardableExecutions), 1);
}

#[test]
fn a_session_completes_by_its_name_with_its_agent_and_state() {
    use shoal_protocol::sessions::{HostName, Origin};
    assert_eq!(
        completion_for(&["attach"], "session"),
        Some(Completion::Live(Target::Sessions))
    );
    let place = Origin::created(HostName::Zmx, "work".to_owned());
    let attached = crate::terminal::Session {
        agent: Some("claude".into()),
        ..crate::terminal::Session::open("work".into(), 1, &place)
    };
    let bare = crate::terminal::Session::open("shell".into(), 0, &place);
    assert_eq!(
        shown(agents::session_candidates(&[attached, bare])),
        [
            described("work", "claude, attached"),
            ("shell".into(), None)
        ]
    );
}

#[test]
fn an_action_completes_from_the_typed_threads_surface() {
    assert_eq!(
        completion_for(&["send"], "action"),
        Some(Completion::Live(Target::SurfaceActions))
    );
    let words: Vec<OsString> = "shoal send s3/t2 --action "
        .split(' ')
        .map(OsString::from)
        .collect();
    let typed = Typed::of(&crate::cli::Cli::command(), &words, Default::default());
    assert_eq!(
        typed.thread.map(|thread| thread.to_string()),
        Some("s3/t2".into())
    );
    let choices = ["Keep".to_owned(), "Drop".to_owned()];
    let surface = shoal_protocol::surfaces::Surface::choices(&choices, None, None);
    assert_eq!(
        shown(coordination::surface_action_candidates(&surface)),
        [described("1", "Keep"), described("2", "Drop")]
    );
}

#[test]
fn a_checkpoint_completes_with_its_name_else_its_cause() {
    let checkpoint = |number: u32, name: Option<&str>| -> Checkpoint {
        record(serde_json::json!({
            "worktree_id": "space",
            "repository_id": "repo",
            "number": number,
            "name": name,
            "cause": "agent_stopped",
            "branch": "main",
            "head": "0000000000000000000000000000000000000000",
            "commit": "0000000000000000000000000000000000000000",
            "files_omitted": false,
            "created_at": 0,
            "expires_at": 0,
        }))
    };
    let checkpoints = [
        checkpoint(1, Some("before the rebase")),
        checkpoint(2, None),
    ];
    assert_eq!(
        shown(agents::checkpoint_candidates(&checkpoints)),
        [
            described("1", "before the rebase"),
            described("2", "agent_stopped"),
        ]
    );
}

#[test]
fn a_running_demo_completes_with_its_kind() {
    let demo: Running = record(serde_json::json!({
        "workspace_id": "space",
        "workspace": "fix-login",
        "execution_id": "execution",
        "started_at": 0,
        "has_run": true,
        "kind": "web",
        "id": "start",
        "name": "site",
        "host": "terminal",
    }));
    assert_eq!(
        shown(agents::demo_candidates(&[demo])),
        [described("site", "web")]
    );
}

#[test]
fn a_hub_member_completes_by_its_number_else_its_id() {
    let member = |id: &str, number: u32, name: &str| -> Member {
        record(serde_json::json!({
            "id": id,
            "number": number,
            "name": name,
            "version": null,
            "joined_at": 0,
            "last_seen": null,
            "connected": true,
            "hub": false,
        }))
    };
    let members = [member("laptop-id", 2, "laptop"), member("new-id", 0, "new")];
    let machines = [described("m2", "laptop"), described("new-id", "new")];
    assert_eq!(shown(machines::member_candidates(&members)), machines);
}

#[test]
fn a_recommendation_completes_the_typed_choices_by_number() {
    assert_eq!(
        completion_for(&["send"], "recommend"),
        Some(Completion::Fixed(Fixed::Choices))
    );
    let line = "shoal send 3.2 Which? --choice Keep --choice Drop --recommend ";
    let words: Vec<OsString> = line.split(' ').map(OsString::from).collect();
    let typed = Typed::of(&crate::cli::Cli::command(), &words, Default::default());
    assert_eq!(typed.choices, ["Keep", "Drop"]);
    assert_eq!(
        shown(typed.fixed(Fixed::Choices, "".as_ref())),
        [described("1", "Keep"), described("2", "Drop")]
    );
    assert_eq!(
        shown(typed.fixed(Fixed::Choices, "2".as_ref())),
        [described("2", "Drop")]
    );
}

#[test]
fn a_recommendation_completes_only_numbers_that_mark_their_own_choice() {
    use shoal_protocol::surfaces::Surface;
    // `2` names the first choice by its text before the second by number.
    let choices = ["2".to_owned(), "Drop".to_owned()];
    let offered = shown(choice_candidates(&choices));
    assert_eq!(offered, [described("1", "2")]);
    for (value, choice) in offered {
        let surface = Surface::choices(&choices, Some(&value), None);
        assert_eq!(surface.recommendation(), choice, "{value}");
    }
}

#[test]
fn a_kept_branch_completes_with_its_repository_and_subject() {
    let kept: KeptBranch = record(serde_json::json!({
        "repository_id": "repo",
        "repository": "shoal",
        "branch": "fix-login",
        "head": "0123456789abcdef0123456789abcdef01234567",
        "kept_at": 0,
        "unpushed_commits": 2,
        "committed_at": 0,
        "subject": "Retry the login",
    }));
    assert_eq!(
        shown(repository::kept_branch_candidates(&[kept])),
        [described("fix-login", "shoal: Retry the login")]
    );
}

#[test]
fn an_installed_runtime_or_device_completes_by_its_identifier() {
    let catalog = SimulatorCatalog {
        device_types: vec![record(serde_json::json!({
            "identifier": "com.apple.iPhone-17",
            "name": "iPhone 17",
        }))],
        runtimes: vec![
            record(serde_json::json!({
                "identifier": "com.apple.iOS-27-0",
                "name": "iOS 27.0",
                "isAvailable": true,
            })),
            record(serde_json::json!({
                "identifier": "com.apple.iOS-26-0",
                "name": "iOS 26.0",
                "isAvailable": false,
            })),
        ],
        policy: Default::default(),
        preferred: vec![],
        inventory_error: None,
    };
    assert_eq!(
        shown(leases::runtime_candidates(&catalog)),
        [described("com.apple.iOS-27-0", "iOS 27.0")]
    );
    assert_eq!(
        shown(leases::device_type_candidates(&catalog)),
        [described("com.apple.iPhone-17", "iPhone 17")]
    );
}

#[test]
fn a_lease_completes_after_the_space_typed_before_it() {
    let kinds = |current: &str| -> Vec<String> {
        (shown(leases::kinds(current)).into_iter())
            .map(|(value, _)| value)
            .collect()
    };
    for (typed, kind) in [("", "ports"), ("s12/po", "s12/ports")] {
        let offered = kinds(typed);
        assert!(offered.contains(&kind.to_owned()), "{typed}: {offered:?}");
    }
    assert!(kinds("ports/").is_empty() && kinds("s12/ports/").is_empty());
}

#[test]
fn only_a_secret_that_needs_approval_completes_to_acquire() {
    let secret = |name: &str, requires_approval: bool| {
        serde_json::json!({
            "name": name,
            "tools": [],
            "requires_approval": requires_approval,
            "approval_lifetime": "workspace",
        })
    };
    let catalog = record(serde_json::json!({
        "secrets": [secret("OPEN", false), secret("GATED", true)],
    }));
    let offered = leases::acquirable(&catalog, shoal_selectors::LeaseKind::Secrets);
    assert_eq!(offered, ["secrets/GATED"]);
}

#[test]
fn send_completes_what_it_sends_to_then_no_text() {
    let Some(Completion::ThenText(Target::Selectors(accepts))) = completion_for(&["send"], "args")
    else {
        panic!("send completes no selector first");
    };
    use shoal_selectors::Kind;
    assert!(accepts.sets);
    let kinds = [Kind::Space, Kind::Thread, Kind::Post, Kind::Issue, Kind::Pr];
    assert_eq!(accepts.kinds, kinds);
    let second = |line: &str| {
        let words: Vec<OsString> = line.split(' ').map(OsString::from).collect();
        Typed::of(&crate::cli::Cli::command(), &words, Default::default())
            .completes_second_of_pair("args")
    };
    assert!(!second("shoal send 3"));
    assert!(second("shoal send 3.2 Th"));
}

#[test]
fn space_record_arguments_complete_the_spaces_records() {
    let live = |target| Some(Completion::Live(target));
    for (path, flag, target) in [
        (&["files", "cp"][..], "files", Target::AttachedFiles),
        (&["files", "rm"], "files", Target::AttachedFiles),
        (&["files", "add"], "id", Target::AttachedFileIds),
        (&["files", "cp"], "id", Target::AttachedFileIds),
        (&["files", "rm"], "id", Target::AttachedFileIds),
        (&["progress"], "remove-blocker", Target::Blockers),
        (&["set"], "remove-blocker", Target::Blockers),
        (&["set"], "add-blocker", Target::BlockingWork),
    ] {
        assert_eq!(completion_for(path, flag), live(target), "{path:?} {flag}");
    }
}

#[test]
fn an_attached_file_completes_with_its_title() {
    let file = |name: &str, title: Option<&str>| -> AttachedFile {
        record(serde_json::json!({
            "id": 1,
            "space": {"id": "space", "name": "fix-login", "kind": "workspace"},
            "source": "added",
            "name": name,
            "title": title,
            "path": "/files/1",
            "bytes": 10,
            "created_at": 0,
            "attached_by": {"kind": "user"},
        }))
    };
    let files = [
        file("chart.html", Some("Latency by region")),
        file("notes.md", None),
    ];
    assert_eq!(
        shown(coordination::attached_file_candidates(&files)),
        [
            described("chart.html", "Latency by region"),
            ("notes.md".into(), None),
        ]
    );
    assert_eq!(
        shown(coordination::attached_file_id_candidates(&files[1..])),
        [described("1", "notes.md")]
    );
}

#[test]
fn a_blocker_completes_by_what_selects_it_with_its_reason() {
    let blocker: RecordedBlocker = record(serde_json::json!({
        "kind": "issue",
        "target": "https://github.com/o/r/issues/7",
        "name": "https://github.com/o/r/issues/7",
        "reason": "CI runner is down",
    }));
    let help = "https://github.com/o/r/issues/7: CI runner is down";
    assert_eq!(
        shown(coordination::blocker_candidates(&[blocker])),
        [described("https://github.com/o/r/issues/7", help)]
    );
}

#[test]
fn edits_complete_in_the_space_their_commands_resolve() {
    let temporary = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(temporary.path()).unwrap();
    std::fs::create_dir_all(root.join("own")).unwrap();
    std::fs::create_dir_all(root.join("child/src")).unwrap();
    let own = shoal_protocol::test_support::workspace("own", "repo", "own", &root.join("own"));
    let child =
        shoal_protocol::test_support::workspace("child", "repo", "child", &root.join("child"));
    // The daemon lists a scoped caller's own workspace first.
    let workspaces = [own, child];
    let in_child = WorkspaceContext::from_directory(&workspaces, Some(&root.join("child/src")));
    let space = |typed: Option<&str>, chat: Option<&str>, scoping| {
        let typed = typed.map(|typed| SpaceSelector::parse(typed).unwrap());
        own_space(typed.as_ref(), chat.map(SpaceId::from), scoping, &in_child)
            .map(|space| space.to_string())
    };
    // A scoped agent's bare numbers name its own workspace, not the
    // child it stands in.
    assert_eq!(space(None, None, Scoping::Scoped), Some("own".into()));
    assert_eq!(space(None, None, Scoping::Unscoped), Some("child".into()));
    assert_eq!(
        space(None, Some("chat"), Scoping::Unscoped),
        Some("chat".into())
    );
    assert_eq!(
        space(Some("7"), Some("chat"), Scoping::Scoped),
        Some("s7".into())
    );
}

#[test]
fn a_copys_checkpoint_completes_from_the_workspace_it_copies() {
    let copy = |line: &str| {
        let words: Vec<OsString> = line.split(' ').map(OsString::from).collect();
        let typed = Typed::of(&crate::cli::Cli::command(), &words, Default::default());
        typed.copy.as_ref().map(ToString::to_string)
    };
    assert_eq!(
        copy("shoal start --copy 2 --checkpoint "),
        Some("s2".into())
    );
    assert_eq!(
        copy("shoal start --copy s3 --checkpoint "),
        Some("s3".into())
    );
    // A copy of the current workspace takes its own checkpoints.
    assert_eq!(copy("shoal start --copy --checkpoint "), None);
}

#[test]
fn a_chats_records_complete_for_the_chat_not_the_workspace_it_runs_in() {
    let root = std::path::Path::new("/work");
    let host = shoal_protocol::test_support::workspace("host", "repo", "host", &root.join("host"));
    let child =
        shoal_protocol::test_support::workspace("child", "repo", "child", &root.join("child"));
    let mut chat =
        shoal_protocol::test_support::chat("chat", Some("repo"), "chat", &root.join("host"));
    chat.children = vec![SpaceRef {
        id: "child".into(),
        name: "child".into(),
        worktree: None,
    }];
    let spaces = Spaces(vec![
        shoal_protocol::test_support::space(&host),
        shoal_protocol::test_support::space(&child),
        chat,
    ]);
    let current = |own_chat: Option<&str>, here: &Workspace| {
        current_space(None, own_chat.map(SpaceId::from), &spaces, Some(here))
            .map(|space| space.id.to_string())
    };
    assert_eq!(current(Some("chat"), &host), Some("chat".into()));
    assert_eq!(current(Some("chat"), &child), Some("child".into()));
    assert_eq!(current(None, &host), Some("host".into()));
    let typed = SpaceSelector::id(&SpaceId::from("child"));
    let named = current_space(Some(&typed), Some("chat".into()), &spaces, Some(&host));
    assert_eq!(
        named.map(|space| space.id.to_string()),
        Some("child".into())
    );
}

#[test]
fn a_steps_blockers_complete_for_its_step() {
    let blocker = |target: &str| serde_json::json!({"kind": "issue", "target": target, "name": target, "reason": "waits"});
    let progress: Progress = record(serde_json::json!({
        "status": null,
        "steps": [
            {"name": "plan", "done": true},
            {"name": "build", "done": false, "blockers": [blocker("step")]},
        ],
        "blockers": [blocker("space")],
        "updated_at": 0,
    }));
    let targets = |step: Option<usize>| {
        let step = step.map(shoal_protocol::test_support::step_number);
        (coordination::blockers_of(&progress, step).iter())
            .map(|blocker| blocker.target.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(targets(None), ["space"]);
    assert_eq!(targets(Some(2)), ["step"]);
    assert!(targets(Some(1)).is_empty());
    assert!(targets(Some(3)).is_empty());
}

#[test]
fn issues_complete_only_for_the_repository_the_command_targets() {
    let named = |line: &str| {
        let words: Vec<OsString> = line.split(' ').map(OsString::from).collect();
        let typed = Typed::of(&crate::cli::Cli::command(), &words, Default::default());
        typed.repository.clone()
    };
    assert_eq!(
        named("shoal start --repo other --issue "),
        Some("other".into())
    );
    assert_eq!(named("shoal start other --issue "), Some("other".into()));
    // A repository's URL or an item's link names its repository.
    assert_eq!(
        named("shoal start https://github.com/o/b --issue "),
        Some("https://github.com/o/b".into())
    );
    assert_eq!(
        named("shoal start https://github.com/o/b/pull/3 --issue "),
        Some("https://github.com/o/b".into())
    );
    assert_eq!(named("shoal start --issue "), None);
    // A number names an issue, unless the start names its issue another way.
    assert_eq!(named("shoal start 42 --mode "), None);
    assert_eq!(named("shoal start 42 --issue "), Some("42".into()));
    let own = RepositoryId::from("own");
    let other = RepositoryId::from("other");
    assert!(offers_own_issues(Some(&own), None));
    assert!(offers_own_issues(Some(&own), Some(&own)));
    assert!(!offers_own_issues(Some(&own), Some(&other)));
}

#[test]
fn triggers_complete_from_the_repositorys_config_not_a_worktrees() {
    let global = Config::from_toml("[triggers.nightly]\non = 'timer'\nevery = '24h'\n").unwrap();
    let layer = |name: &str| ConfigLayers {
        worktree_file: crate::config::repo::parse(&format!(
            "[triggers.{name}]\non = 'timer'\nevery = '1h'\n"
        ))
        .unwrap(),
        ..Default::default()
    };
    // A branch's worktree renamed the trigger its registered checkout runs.
    let worktree = layered_settings(&global, &layer("renamed"));
    let settings = with_repository_triggers(worktree, &global, Some(&layer("triage")));
    assert_eq!(settings.names.triggers, ["nightly", "triage"]);
}

#[test]
fn a_space_named_by_an_issue_or_pr_completes_none_of_its_records() {
    let daemon_resolves_target = |line: &str| {
        let words: Vec<OsString> = line.split(' ').map(OsString::from).collect();
        Typed::of(&crate::cli::Cli::command(), &words, Default::default()).daemon_resolves_target
    };
    assert!(daemon_resolves_target("shoal files rm --pr 42 "));
    assert!(daemon_resolves_target(
        "shoal files rm --space https://github.com/o/r/pull/42 "
    ));
    assert!(!daemon_resolves_target("shoal files rm --space s3 "));
    // Lease commands take the flags before or after the path.
    assert!(daemon_resolves_target("shoal release --pr 42 "));
    assert!(daemon_resolves_target(
        "shoal release resources/devices --issue 7 --name "
    ));
    assert!(!daemon_resolves_target("shoal release "));
    assert!(!daemon_resolves_target("shoal files rm "));
    // An issue a command takes for itself names no space.
    assert!(!daemon_resolves_target(
        "shoal start --issue 4 --checkpoint "
    ));
    assert!(!daemon_resolves_target("shoal start --pr 4 --issue "));
}

#[test]
fn a_launchs_issues_belong_to_the_repository_its_spaces_name() {
    let root = std::path::Path::new("/work");
    let in_a = shoal_protocol::test_support::workspace("in-a", "a", "in-a", &root.join("a"));
    let in_b = shoal_protocol::test_support::workspace("in-b", "b", "in-b", &root.join("b"));
    let spaces = Spaces(vec![
        shoal_protocol::test_support::space(&in_a),
        shoal_protocol::test_support::space(&in_b),
        shoal_protocol::test_support::chat("bare", None, "chat", root),
    ]);
    let id = |id: &str| SpaceSelector::id(&SpaceId::from(id));
    let (a, b, bare, top) = (
        id("in-a"),
        id("in-b"),
        id("bare"),
        SpaceSelector::parse("0").unwrap(),
    );
    let repository = |named: Option<&str>, launch: [Option<&SpaceSelector>; 3]| {
        launch_repository(named.map(RepositoryId::from), launch, &spaces)
            .unwrap()
            .map(|repository| repository.to_string())
    };
    assert_eq!(
        repository(Some("c"), [None, Some(&b), None]),
        Some("c".into())
    );
    assert_eq!(
        repository(None, [Some(&a), Some(&b), None]),
        Some("a".into())
    );
    assert_eq!(repository(None, [None, Some(&b), None]), Some("b".into()));
    // A parent without a repository, or the top level, leaves it to a copy.
    assert_eq!(
        repository(None, [None, Some(&bare), Some(&b)]),
        Some("b".into())
    );
    assert_eq!(repository(None, [None, Some(&top), None]), None);
    assert_eq!(repository(None, [None, None, None]), None);
    let unknown = id("gone");
    assert!(launch_repository(None, [None, Some(&unknown), None], &spaces).is_err());
    let typed = |line: &str| {
        let words: Vec<OsString> = line.split(' ').map(OsString::from).collect();
        let typed = Typed::of(&crate::cli::Cli::command(), &words, Default::default());
        (typed.parent.clone(), typed.in_workspace.clone())
    };
    let two = SpaceSelector::parse("2").ok();
    assert_eq!(
        typed("shoal start --parent 2 --issue "),
        (two.clone(), None)
    );
    assert_eq!(typed("shoal start --in s2 --issue "), (None, two));
}

#[test]
fn a_command_reads_the_config_the_daemon_reads_for_its_space() {
    let root = std::path::Path::new("/work");
    let workspace = shoal_protocol::test_support::workspace("here", "a", "here", &root.join("a"));
    let workspace = shoal_protocol::test_support::space(&workspace);
    let chat = shoal_protocol::test_support::chat("talk", Some("b"), "chat", &root.join("b"));
    let bare = shoal_protocol::test_support::chat("bare", None, "chat", root);
    let targets = |space: &Space| format!("{:?}", space_targets(space));
    let shown = |config: &str, triggers: &str| {
        format!("ConfigTargets {{ config: {config}, triggers: {triggers} }}")
    };
    // A workspace reads its worktree's config; its triggers run from its
    // repository's checkout.
    assert_eq!(
        targets(&workspace),
        shown(
            r#"Space(Id(SpaceId("here")))"#,
            r#"Some(Id(RepositoryId("a")))"#
        )
    );
    assert_eq!(
        targets(&chat),
        shown(
            r#"Space(Id(SpaceId("talk")))"#,
            r#"Some(Id(RepositoryId("b")))"#
        )
    );
    // A chat without a repository runs the global config's triggers alone.
    assert_eq!(
        targets(&bare),
        shown(r#"Space(Id(SpaceId("bare")))"#, "None")
    );
}

#[test]
fn a_contributions_tracked_triggers_never_complete() {
    let global = Config::from_toml("[triggers.nightly]\non = 'timer'\nevery = '24h'\n").unwrap();
    let tracked = || ConfigLayers {
        worktree_file: crate::config::repo::parse(
            "[triggers.theirs]\non = 'timer'\nevery = '1h'\n",
        )
        .unwrap(),
        ..Default::default()
    };
    let triggers = |layers: Option<ConfigLayers>| {
        let settings = layered_settings(&global, &ConfigLayers::default());
        with_repository_triggers(settings, &global, layers.as_ref())
            .names
            .triggers
    };
    assert_eq!(
        triggers(Some(running_triggers(tracked(), false))),
        ["nightly", "theirs"]
    );
    assert_eq!(
        triggers(Some(running_triggers(tracked(), true))),
        ["nightly"]
    );
    assert_eq!(triggers(None), ["nightly"]);
}

#[test]
fn a_conversion_completes_from_the_space_it_converts() {
    let typed = |line: &str| {
        let words: Vec<OsString> = line.split(' ').map(OsString::from).collect();
        let typed = Typed::of(&crate::cli::Cli::command(), &words, Default::default());
        typed.converting
    };
    assert!(typed("shoal convert "));
    assert!(!typed("shoal start --mode "));
}

#[test]
fn a_space_named_by_an_issue_or_pr_completes_only_the_global_config() {
    let targets = |line: &str| {
        let words: Vec<OsString> = line.split(' ').map(OsString::from).collect();
        let typed = Typed::of(&crate::cli::Cli::command(), &words, Default::default());
        format!("{:?}", typed.named_targets().unwrap())
    };
    assert_eq!(
        targets("shoal demo start --pr 42 "),
        "Some(ConfigTargets { config: Global, triggers: None })"
    );
    assert_eq!(targets("shoal demo start "), "None");
}

#[test]
fn a_scoped_conversion_acts_on_its_own_space_not_the_child_it_stands_in() {
    let temporary = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(temporary.path()).unwrap();
    std::fs::create_dir_all(root.join("child/src")).unwrap();
    let child =
        shoal_protocol::test_support::workspace("child", "repo", "child", &root.join("child"));
    let mut chat = shoal_protocol::test_support::chat("chat", Some("repo"), "chat", &root);
    chat.children = vec![SpaceRef {
        id: "child".into(),
        name: "child".into(),
        worktree: None,
    }];
    let spaces = Spaces(vec![shoal_protocol::test_support::space(&child), chat]);
    let workspaces = spaces.clone().into_workspaces();
    let in_child = WorkspaceContext::from_directory(&workspaces, Some(&root.join("child/src")));
    let acting = |own_first| {
        acted_on(
            None,
            Some("chat".into()),
            own_first,
            Scoping::Unscoped,
            &spaces,
            &in_child,
        )
        .map(|space| space.id.to_string())
    };
    assert_eq!(acting(OwnFirst::Space), Some("chat".into()));
    // A trigger command acts in the caller's chat too.
    assert_eq!(acting(OwnFirst::Chat), Some("chat".into()));
    assert_eq!(acting(OwnFirst::Never), Some("child".into()));
}

#[test]
fn a_named_space_completes_its_files_though_no_listing_has_it() {
    let workspace = shoal_protocol::test_support::workspace(
        "here",
        "repo",
        "here",
        std::path::Path::new("/work/here"),
    );
    let here = shoal_protocol::test_support::space(&workspace);
    let removed = SpaceSelector::id(&SpaceId::from("removed"));
    let space = |typed: Option<&SpaceSelector>, acting| {
        files_space(typed, acting).map(|space| space.to_string())
    };
    assert_eq!(space(Some(&removed), None), Some("removed".into()));
    assert_eq!(space(None, Some(&here)), Some("here".into()));
    assert_eq!(space(None, None), None);
}

#[test]
fn a_files_id_completes_from_the_space_it_takes_files_from() {
    let typed = |line: &str| {
        let words: Vec<OsString> = line.split(' ').map(OsString::from).collect();
        Typed::of(&crate::cli::Cli::command(), &words, Default::default())
    };
    let add = typed("shoal files add --from 3 -s 4 --id ");
    assert_eq!(
        add.from.as_ref().map(ToString::to_string),
        Some("s3".into())
    );
    assert!(!add.daemon_resolves_target);
    // Only the daemon resolves the space an issue or PR names.
    let item = typed("shoal files add --from https://github.com/o/r/pull/3 -s 4 --id ");
    assert!(item.daemon_resolves_target);
    let cp = typed("shoal files cp 3 --id ");
    assert_eq!(cp.from, None);
    assert_eq!(
        cp.workspace.as_ref().map(ToString::to_string),
        Some("s3".into())
    );
}

fn accepts(path: &[&str], flag: &str) -> shoal_selectors::Accepts {
    match completion_for(path, flag) {
        Some(Completion::Live(Target::Selectors(accepts))) => accepts,
        Some(Completion::ThenText(Target::Selectors(accepts))) => accepts,
        other => panic!("{path:?} {flag} completes {other:?}"),
    }
}

/// A selector of `kind` that a position of one kind takes.
pub(super) fn sample(kind: shoal_selectors::Kind) -> &'static str {
    use shoal_selectors::Kind::*;
    match kind {
        Space => "s3",
        Machine => "m1",
        Repository => "r2",
        Alert => "a7",
        Issue => "i42",
        Pr => "pr42",
        Ci => "ci7",
        Thread => "t2",
        Approval => "s3/ap4",
        Post => "s3/t2/post1",
        Review => "s3/review2",
    }
}

/// A selector of `kind` after its owner, for a kind an owner numbers.
fn owned_sample(kind: shoal_selectors::Kind) -> Option<&'static str> {
    use shoal_selectors::Kind::*;
    match kind {
        Issue => Some("r2/i42"),
        Pr => Some("r2/pr42"),
        Ci => Some("r2/ci7"),
        Thread => Some("s3/t2"),
        _ => None,
    }
}

#[test]
fn a_selector_position_completes_each_kind_its_parser_takes() {
    for (path, flag) in [
        (&["view"][..], "item"),
        (&["watch"], "item"),
        (&["watch"], "more"),
        (&["unwatch"], "item"),
        (&["ready"], "item"),
        (&["merge"], "pr"),
        (&["pr", "edit"], "item"),
        (&["pr", "revert"], "item"),
        (&["issue", "open"], "blocker"),
        (&["issue", "edit"], "add-blocker"),
        (&["ci", "rerun"], "run"),
        (&["ci", "ls"], "pr"),
        (&["start"], "ci"),
        (&["alert", "withdraw"], "id"),
        (&["resolve"], "conversation"),
        (&["amend"], "post"),
    ] {
        let parser = argument(path, flag).get_value_parser().clone();
        let command = clap::Command::new("shoal").arg(clap::Arg::new("value").value_parser(parser));
        let accepts = accepts(path, flag);
        for kind in accepts.kinds {
            let sample = sample(*kind);
            let parsed = command.clone().try_get_matches_from(["shoal", sample]);
            assert!(
                parsed.is_ok(),
                "{path:?} {flag} refuses {sample}: {parsed:?}"
            );
            let Some(owned) = owned_sample(*kind) else {
                continue;
            };
            let parsed = command.clone().try_get_matches_from(["shoal", owned]);
            assert_eq!(
                parsed.is_ok(),
                accepts.owned,
                "{path:?} {flag} {owned}: {parsed:?}"
            );
        }
    }
    assert_eq!(
        completion_for(&["progress"], "add-blocker"),
        Some(Completion::Live(Target::NewBlockers))
    );
    assert_eq!(
        accepts(&["link"], "args").kinds,
        accepts(&["unlink"], "args").kinds
    );
    assert!(accepts(&["status"], "space").sets);
    assert!(accepts(&["view"], "item").members);
}

#[test]
fn an_issue_a_space_starts_on_completes_from_its_links() {
    for path in [&["start"][..], &["worktree", "add"]] {
        assert_eq!(
            completion_for(path, "issue"),
            Some(Completion::Live(Target::LinkedIssues)),
            "{path:?}"
        );
    }
}

/// What the decorated completer of `path`'s `flag` offers for `current`,
/// with no daemon to name entities.
fn completed(path: &[&str], flag: &str, current: &str) -> Vec<String> {
    let line = format!("shoal {} {current}", path.join(" "));
    let words: Vec<OsString> = line.split(' ').map(OsString::from).collect();
    let env: crate::env::Environment = [
        (crate::env::TEST_COMPLETION_LIMIT_MS, "1"),
        (crate::env::STATE_DIR, "/nonexistent/shoal-completion-test"),
    ]
    .into_iter()
    .collect();
    let typed = Typed::of(&crate::cli::Cli::command(), &words, env);
    let mut command = crate::cli::Cli::command();
    command.build();
    let mut command = super::decorate::decorate(command, &[], typed);
    for name in path {
        command = command.find_subcommand(name).unwrap().clone();
        command.build();
    }
    let arg = (command.get_arguments())
        .find(|arg| arg.get_long() == Some(flag) || arg.get_id() == flag)
        .unwrap();
    let completer = arg
        .get::<clap_complete::engine::ArgValueCompleter>()
        .unwrap();
    let values = completer.complete(current.as_ref());
    (values.iter())
        .map(|value| value.get_value().to_string_lossy().into_owned())
        .collect()
}

#[test]
fn an_owner_goes_on_with_its_steps_and_sections_without_a_daemon() {
    assert_eq!(completed(&["view"], "item", "pr42/com"), ["pr42/commits"]);
    assert_eq!(completed(&["view"], "item", "m1/mem"), ["m1/memory/free"]);
    let alone = completed(&["view"], "item", "");
    for kind in ["i", "pr", "ci"] {
        let offered = alone.iter().filter(|word| *word == kind).count();
        assert_eq!(offered, 1, "{kind}: {alone:?}");
    }
    assert_eq!(
        completed(&["view"], "item", "s:blocked/name,p"),
        [
            "s:blocked/name,permissions",
            "s:blocked/name,ports",
            "s:blocked/name,priority",
            "s:blocked/name,progress"
        ]
    );
    assert_eq!(
        completed(&["view"], "item", "m[memory/free<10G"),
        ["m[memory/free<10GB", "m[memory/free<10GiB"]
    );
    assert_eq!(completed(&["status"], "space", "m1/s:wo"), ["m1/s:working"]);
    assert_eq!(completed(&["rm"], "space", "s[pri"), ["s[priority"]);
    let steps = completed(&["view"], "space", "m1/");
    assert!(steps.contains(&"m1/s".to_owned()), "{steps:?}");
    // A parent is one space, never a set.
    assert!(completed(&["start"], "parent", "m1/").is_empty());
}

#[test]
fn a_view_offers_the_kinds_it_takes_alone() {
    let alone = completed(&["view"], "item", "");
    for kind in ["i", "pr", "ci", "review"] {
        assert!(alone.contains(&kind.to_owned()), "{alone:?}");
    }
}

#[test]
fn a_grammar_word_and_an_entity_complete_with_what_they_name() {
    use shoal_selectors::{Accepts, Kind};
    let status = Accepts {
        kinds: &Kind::ALL,
        sets: true,
        members: false,
        owned: true,
    };
    let words = shown(super::candidates::selectors::words(status, "r2/"));
    assert!(words.contains(&described("r2/i", "issues")), "{words:?}");
    assert!(words.contains(&described("r2/m", "machines")), "{words:?}");
    let entity = shoal_protocol::entities::Candidate {
        selector: "r2/pr42".parse().unwrap(),
        name: "Fix login".into(),
    };
    assert_eq!(
        shown(vec![super::candidates::selectors::entity_candidate(
            &entity
        )]),
        [described("r2/pr42", "Fix login")]
    );
}

#[test]
fn a_repository_completes_by_its_selector_and_its_name() {
    let repository =
        shoal_protocol::test_support::repository("repo", std::path::Path::new("/repos/shoal"));
    let offered = shown(repository::repository_candidates(&[repository], ""));
    assert!(offered.contains(&described("r1", "shoal")), "{offered:?}");
    assert!(
        offered.iter().any(|(value, _)| value == "shoal"),
        "{offered:?}"
    );
}

#[test]
fn an_item_completes_in_the_repository_repo_names() {
    let words: Vec<OsString> = "shoal pr edit --repo other pr"
        .split(' ')
        .map(OsString::from)
        .collect();
    let typed = Typed::of(&crate::cli::Cli::command(), &words, Default::default());
    assert_eq!(typed.repository.as_deref(), Some("other"));
}

#[test]
fn a_space_an_item_names_completes_no_item_of_the_current_space() {
    use shoal_selectors::Kind;
    let words: Vec<OsString> = "shoal pr edit --space https://git.example.com/o/r/issues/3 pr"
        .split(' ')
        .map(OsString::from)
        .collect();
    let typed = Typed::of(&crate::cli::Cli::command(), &words, Default::default());
    assert!(typed.daemon_resolves_target);
    let known = super::candidates::selectors::known_without_context;
    let kinds = vec![Kind::Space, Kind::Pr, Kind::Thread];
    assert_eq!(known(kinds.clone(), false), [Kind::Space]);
    assert_eq!(known(kinds, true), [Kind::Space, Kind::Pr]);
}

#[test]
fn a_set_names_a_space_only_the_daemon_resolves() {
    let words: Vec<OsString> = "shoal pr edit --space r2/s pr"
        .split(' ')
        .map(OsString::from)
        .collect();
    let typed = Typed::of(&crate::cli::Cli::command(), &words, Default::default());
    assert!(typed.daemon_resolves_target);
}

#[test]
fn a_launchs_items_complete_from_the_repository_it_goes_in() {
    let words: Vec<OsString> = "shoal start --parent s2 --ci ci"
        .split(' ')
        .map(OsString::from)
        .collect();
    let typed = Typed::of(&crate::cli::Cli::command(), &words, Default::default());
    let path = std::path::Path::new("/work/parent");
    let workspace = shoal_protocol::test_support::workspace("parent", "other", "parent", path);
    let mut parent = shoal_protocol::test_support::space(&workspace);
    parent.number = SpaceNumber::from(2);
    let repository = typed.items_repository(&Spaces(vec![parent])).unwrap();
    assert!(
        matches!(&repository, Some(shoal_protocol::repository::Selector::Id(id)) if id.as_str() == "other"),
        "{repository:?}"
    );
}

#[test]
fn a_space_completes_as_no_blocker_of_itself() {
    let candidates = || {
        ["s3", "s4", "i42"]
            .map(CompletionCandidate::new)
            .into_iter()
            .collect::<Vec<_>>()
    };
    let without = super::candidates::selectors::without_space;
    let values = |candidates: Vec<CompletionCandidate>| {
        shown(candidates)
            .into_iter()
            .map(|(value, _)| value)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        values(without(candidates(), Some(SpaceNumber::from(3)))),
        ["s4", "i42"]
    );
    assert_eq!(values(without(candidates(), None)), ["s3", "s4", "i42"]);
}

#[test]
fn entity_label_flags_use_the_visible_inventory() {
    for (command, flag) in [
        ("set", "add-label"),
        ("set", "remove-label"),
        ("start", "label"),
    ] {
        assert_eq!(
            completion_for(&[command], flag),
            Some(Completion::Live(Target::Labels {
                removing: flag == "remove-label"
            })),
            "{command} {flag}"
        );
    }
}
