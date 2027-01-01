use super::*;
use crate::cli::args::items::LinkArgs;
use crate::{
    agent::Agent,
    cli::args::{create::CreateCommand, items::ItemsCommand},
    model::Relation,
};
use std::collections::{BTreeMap, BTreeSet};

fn resolves_json(args: &[&str], setting: Option<&str>) -> anyhow::Result<bool> {
    let mut cli = Cli::try_parse_from(["shoal"].iter().chain(args)).unwrap();
    cli.resolve_output(setting.map(std::ffi::OsStr::new))?;
    Ok(cli.json)
}

#[test]
fn the_command_line_selects_output_before_the_environment() {
    for setting in [None, Some(""), Some("text")] {
        assert!(!resolves_json(&["status"], setting).unwrap());
    }
    assert!(resolves_json(&["status"], Some("json")).unwrap());
    for setting in [None, Some("text"), Some("json")] {
        assert!(resolves_json(&["--json", "status"], setting).unwrap());
        assert!(resolves_json(&["status", "--json"], setting).unwrap());
        assert!(!resolves_json(&["status", "--text"], setting).unwrap());
    }
    assert!(resolves_json(&["--json", "status", "--text"], None).is_err());
    assert!(resolves_json(&["--text", "status", "--json"], None).is_err());
}

#[test]
fn an_invalid_output_setting_fails_unless_the_command_line_selects_one() {
    assert!(resolves_json(&["status"], Some("JSON")).is_err());
    assert!(resolves_json(&["--json", "status"], Some("yaml")).unwrap());
    assert!(!resolves_json(&["--text", "status"], Some("yaml")).unwrap());
}

/// Builds each command's deferred arguments and checks that its
/// description stays the one its parent lists.
fn assert_descriptions_survive_deferral(command: &clap::Command) {
    for listed in command.get_subcommands() {
        let mut built = listed.clone();
        // Builds this command alone, leaving its subcommands deferred.
        let _ = built.render_usage();
        let name = built.get_name();
        assert_eq!(built.get_about(), listed.get_about(), "{name}");
        assert_eq!(built.get_long_about(), listed.get_long_about(), "{name}");
        assert_descriptions_survive_deferral(&built);
    }
}

#[test]
fn deferred_arguments_keep_each_command_description() {
    let mut root = <Cli as clap::CommandFactory>::command();
    let _ = root.render_usage();
    assert_descriptions_survive_deferral(&root);
}

#[test]
fn agent_cli_and_config_spellings_remain_compatible() {
    for spelling in [
        "codex",
        "claude",
        "happy-claude",
        "happy-codex",
        "my-agent_2",
        "t3",
    ] {
        let expected: Agent = spelling.parse().unwrap();
        assert_eq!(expected.name(), spelling);
        let parsed = Cli::try_parse_from(["shoal", "start", "--agent", spelling]).unwrap();
        let Some(Command::Create(CreateCommand::Start(start))) = parsed.command else {
            panic!("wrong command")
        };
        let agent = start.agent;
        assert_eq!(agent, Some(expected.clone()));
        let text = format!("agents.default = {spelling:?}");
        let global = crate::config::Config::from_toml(&text).unwrap();
        let repo: crate::config::repo::RepoConfig = toml::from_str(&text).unwrap();
        assert_eq!(global.repository.agents.default, agent);
        assert_eq!(repo.agents.default, agent);
        assert_eq!(serde_json::to_value(&expected).unwrap(), spelling);
        assert_eq!(
            serde_json::from_value::<Agent>(spelling.into()).unwrap(),
            expected
        );
    }
    for invalid in ["Codex", "happy-Codex", "", "two words", "-agent"] {
        assert!(Cli::try_parse_from(["shoal", "start", "--agent", invalid]).is_err());
        let text = format!("agents.default = {invalid:?}");
        assert!(crate::config::Config::from_toml(&text).is_err());
        assert!(toml::from_str::<crate::config::repo::RepoConfig>(&text).is_err());
        let recorded = serde_json::from_value::<Agent>(invalid.into()).unwrap();
        assert_eq!(recorded.name(), invalid);
    }
}

#[test]
fn link_arguments_end_with_a_relation_after_an_item_s_selector() {
    use crate::cli::args::items::ItemWord;
    use crate::forge::items::link::LinkKind;
    let split = |args: &[&str]| {
        let parsed = Cli::try_parse_from(args).unwrap();
        let Some(Command::Items(ItemsCommand::Link(LinkArgs { items, .. }))) = parsed.command
        else {
            panic!("wrong command")
        };
        items.split()
    };
    let item = |args: &[&str]| {
        let (items, relation) = split(args).unwrap();
        let named = match items.item {
            Some(ItemWord::Item(item)) => Some((item.kind, item.input.to_string())),
            None => None,
            Some(other) => panic!("{other:?}"),
        };
        (named, relation)
    };
    assert_eq!(
        item(&["shoal", "link", "i42", "assigned"]),
        (Some((LinkKind::Issue, "42".into())), Relation::Assigned)
    );
    assert_eq!(
        item(&["shoal", "link", "pr42", "related"]),
        (Some((LinkKind::Pr, "42".into())), Relation::Related)
    );
    assert_eq!(item(&["shoal", "link", "opened"]), (None, Relation::Opened));
    let url = "https://forge.example/team/repo/issues/1";
    assert_eq!(
        item(&["shoal", "link", url, "assigned"]),
        (Some((LinkKind::Issue, url.into())), Relation::Assigned)
    );
    // Several kinds fit, so a bare number names none, and a kind word
    // before the item is no longer the grammar.
    for refused in [&["42"][..], &["#42"], &["space4"], &["issue", "42"]] {
        let args = [&["shoal", "link"][..], refused, &["assigned"]].concat();
        let parsed = Cli::try_parse_from(&args);
        assert!(
            parsed.is_err() || split(&args).is_err(),
            "{args:?} was taken"
        );
    }
    assert!(Cli::try_parse_from(["shoal", "link"]).is_err());
}

#[test]
fn done_remains_available_to_agents() {
    for args in [vec!["shoal", "done"], vec!["shoal", "done", "--cleanup"]] {
        let command = Cli::try_parse_from(args).unwrap().command.unwrap();
        assert_eq!(command.permission(), None);
    }
}

#[test]
fn label_ls_reads_a_named_repository_without_a_permission() {
    let parsed = Cli::try_parse_from(["shoal", "label", "ls", "--repo", "team/tool"]);
    let command = parsed.unwrap().command.unwrap();
    assert_eq!(command.permission(), None);
    let Command::Repository(RepositoryCommand::Label {
        command: args::repository::LabelCommand::Ls(listing),
    }) = command
    else {
        panic!("label ls parsed as {command:?}");
    };
    assert_eq!(listing.repository.repo.as_deref(), Some("team/tool"));
    assert!(Cli::try_parse_from(["shoal", "repo", "labels"]).is_err());
}

#[test]
fn config_show_and_reference_are_available_to_workspace_processes() {
    let show = Cli::try_parse_from(["shoal", "config", "show", "4"]).unwrap();
    assert_eq!(show.command.unwrap().permission(), None);
    let reference = Cli::try_parse_from(["shoal", "config", "reference"]).unwrap();
    assert_eq!(reference.command.unwrap().permission(), None);
    let reset = Cli::try_parse_from(["shoal", "config", "reset"]).unwrap();
    assert_eq!(
        reset.command.unwrap().permission(),
        Some(PermissionKey::Admin)
    );
}

#[test]
fn only_the_users_terminal_edits_the_shared_config() {
    let parsed = |args: &[&str]| Cli::try_parse_from(args).unwrap().command.unwrap();
    for verb in [
        ["set", "agents.default", "codex"].as_slice(),
        &["unset", "agents.default"],
    ] {
        let mut args = vec!["shoal", "config"];
        args.extend(verb);
        assert!(!parsed(&args).belongs_to_user(), "{args:?}");
        args.push("--shared");
        assert!(parsed(&args).belongs_to_user(), "{args:?}");
    }
}

#[test]
fn the_daemon_permission_governs_the_service_commands() {
    let reload = Cli::try_parse_from(["shoal", "config", "reload"]).unwrap();
    assert_eq!(reload.command.unwrap().permission(), None);
    for args in [
        vec!["shoal", "daemon", "start"],
        vec!["shoal", "daemon", "stop"],
        vec!["shoal", "daemon", "restart"],
        vec!["shoal", "daemon", "install"],
        vec!["shoal", "daemon", "run"],
        vec!["shoal", "update"],
        vec!["shoal", "update", "--version", "0.40.2"],
    ] {
        let command = Cli::try_parse_from(&args).unwrap().command.unwrap();
        assert_eq!(
            command.permission(),
            Some(PermissionKey::Daemon),
            "{args:?}"
        );
    }
}

#[test]
fn serving_the_public_api_takes_the_scope_token() {
    let command = Cli::try_parse_from(["shoal", "rpc"])
        .unwrap()
        .command
        .unwrap();

    assert!(command.needs_scope_token());
}

#[test]
fn reading_the_slow_record_takes_the_scope_token_and_no_permission() {
    for args in [
        vec!["shoal", "daemon", "slow"],
        vec!["shoal", "daemon", "slow", "--machine", "desk"],
    ] {
        let command = Cli::try_parse_from(&args).unwrap().command.unwrap();
        assert_eq!(command.permission(), None, "{args:?}");
        assert!(command.needs_scope_token(), "{args:?}");
    }
}

#[test]
fn dumping_the_store_takes_the_scope_token_and_the_read_store_permission() {
    for args in [
        vec!["shoal", "daemon", "dump"],
        vec!["shoal", "daemon", "dump", "--records"],
        vec!["shoal", "daemon", "dump", "--database", "copy.db"],
    ] {
        let command = Cli::try_parse_from(&args).unwrap().command.unwrap();
        assert_eq!(
            command.permission(),
            Some(PermissionKey::ReadStore),
            "{args:?}"
        );
        assert!(command.needs_scope_token(), "{args:?}");
    }
}

#[test]
fn only_a_move_outside_the_hub_is_the_admin_permission_s() {
    let joined = Cli::try_parse_from(["shoal", "move", "3", "--machine", "desk"]).unwrap();
    assert_eq!(joined.command.unwrap().permission(), None);
    for args in [
        vec!["shoal", "move", "3", "--ssh", "desk"],
        vec!["shoal", "move", "3", "-o", "work.shoal"],
    ] {
        let command = Cli::try_parse_from(&args).unwrap().command.unwrap();
        assert_eq!(command.permission(), Some(PermissionKey::Admin), "{args:?}");
    }
}

#[test]
fn skipping_setup_is_the_admin_permission_s() {
    let skip = Cli::try_parse_from(["shoal", "setup", "--skip"]).unwrap();
    assert_eq!(
        skip.command.unwrap().permission(),
        Some(PermissionKey::Admin)
    );
    let retry = Cli::try_parse_from(["shoal", "setup"]).unwrap();
    assert_eq!(retry.command.unwrap().permission(), None);
}

#[test]
fn cleanup_commands_are_the_admin_permission_s() {
    for args in [
        vec!["shoal", "cleanup"],
        vec!["shoal", "cleanup", "--dry-run"],
        vec!["shoal", "cleanup", "spaces", "--repo", "project"],
        vec!["shoal", "cleanup", "branches", "--all", "--yes"],
        vec!["shoal", "cleanup", "caches", "--dry-run"],
    ] {
        let command = Cli::try_parse_from(args).unwrap().command.unwrap();
        assert_eq!(command.permission(), Some(PermissionKey::Admin));
    }
}

#[test]
fn registering_a_contribution_is_the_admin_permission_s() {
    let args = ["shoal", "contribute", "https://github.com/owner/repo"];
    let command = Cli::try_parse_from(args).unwrap().command.unwrap();
    assert_eq!(command.permission(), Some(PermissionKey::Admin));
}

#[test]
fn only_an_unknown_top_level_name_points_to_shoal_run() {
    let refused = |args: &[&str]| {
        let error = Cli::try_parse_from(args).unwrap_err();
        assert_eq!(
            error.kind(),
            clap::error::ErrorKind::InvalidSubcommand,
            "{args:?}"
        );
        names_unknown_command(&error, args.iter().map(OsString::from))
    };
    // A removed built-in's name runs nothing, as a configured command's does.
    assert!(refused(&["shoal", "approve"]));
    assert!(refused(&["shoal", "--json", "approve", "3"]));
    assert!(!refused(&["shoal", "repo", "approve"]));
}

/// Each built-in command below `command`, with its deferred arguments built,
/// and its path below `shoal`.
fn built_in_commands(
    command: &clap::Command,
    path: &[String],
) -> Vec<(Vec<String>, clap::Command)> {
    let mut commands = Vec::new();
    for listed in command.get_subcommands() {
        let mut built = listed.clone();
        let _ = built.render_usage();
        let mut below = path.to_vec();
        below.push(built.get_name().to_owned());
        commands.extend(built_in_commands(&built, &below));
        commands.push((below, built));
    }
    commands
}

#[test]
fn unknown_input_fails_at_every_built_in_level() {
    use clap::error::ErrorKind;

    let mut root = <Cli as clap::CommandFactory>::command();
    let _ = root.render_usage();
    let mut commands = built_in_commands(&root, &[]);
    commands.push((Vec::new(), root));
    let mut failures = Vec::new();
    for (path, command) in &commands {
        let mut expected = vec![
            ("--bogus-flag", ErrorKind::UnknownArgument),
            ("-h", ErrorKind::DisplayHelp),
        ];
        // A word a positional argument takes is a value, not a subcommand;
        // the top level runs it as a configured command.
        if command.has_subcommands()
            && command.get_positionals().next().is_none()
            && !path.is_empty()
        {
            expected.push(("bogus-subcommand", ErrorKind::InvalidSubcommand));
        }
        for (word, kind) in expected {
            let words = std::iter::once("shoal")
                .chain(path.iter().map(String::as_str))
                .chain([word]);
            let result = <Cli as clap::CommandFactory>::command().try_get_matches_from(words);
            if result.as_ref().err().map(clap::Error::kind) != Some(kind) {
                failures.push(format!("shoal {} {word}", path.join(" ")));
            }
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

#[test]
fn only_wrappers_that_never_replace_themselves_claim_privacy_grants() {
    let wraps = |args: &[&str]| {
        let cli = Cli::try_parse_from(["shoal", "internal"].iter().chain(args)).unwrap();
        cli.command.as_ref().is_some_and(Command::wraps_execution)
    };
    assert!(wraps(&["place", "--host", "zmx", "{}"]));
    assert!(wraps(&[
        "session", "w", "claude", "--host", "zmx", "--", "claude"
    ]));
    assert!(wraps(&["detached", "w", "--log", "l", "--", "claude"]));
    assert!(wraps(&["demo", "w", "--launch", "{}", "--", "npm"]));
    // `launch` and `secret-tool` replace themselves with the program they
    // start; `queue-start` ends once the agent it starts runs elsewhere.
    assert!(!wraps(&["launch", "file"]));
    assert!(!wraps(&["secret-tool", "launchers", "aws", "--", "s3"]));
    assert!(!wraps(&["queue-start", "entry"]));
    // `take-over` continues a wrapper in its process, which keeps the
    // responsibility it had.
    assert!(!wraps(&[
        "take-over",
        "w",
        "--agent",
        "claude",
        "--connection",
        "3"
    ]));
    assert!(
        !Cli::try_parse_from(["shoal", "status"])
            .unwrap()
            .command
            .as_ref()
            .is_some_and(Command::wraps_execution)
    );
}

#[test]
fn only_the_managed_daemon_claims_privacy_grants_as_a_daemon() {
    let managed = |args: &[&str]| {
        let cli = Cli::try_parse_from(["shoal", "daemon"].iter().chain(args)).unwrap();
        cli.command
            .as_ref()
            .is_some_and(Command::runs_managed_daemon)
    };
    assert!(managed(&["run", "--managed"]));
    assert!(!managed(&["run"]));
    assert!(!managed(&["restart"]));
}

#[test]
fn start_takes_an_optional_in_and_issue_and_refuses_flags_its_space_cannot_use() {
    let start = |args: &[&str]| {
        let cli = Cli::try_parse_from(["shoal", "start"].iter().chain(args))?;
        let Some(Command::Create(CreateCommand::Start(start))) = cli.command else {
            panic!("expected start");
        };
        Ok::<_, clap::Error>(*start)
    };
    // Without a value, --issue and --pr offer the open ones.
    let plan = start(&["--mode", "plan", "--issue"]).unwrap();
    assert_eq!(plan.issue, Some(None));
    assert_eq!(start(&["--pr"]).unwrap().pr, Some(None));
    let inside = start(&["--in", "--mode", "chat"]).unwrap();
    assert_eq!(inside.in_workspace, Some(None));
    // A chat in the worktree is a new space, which may be disposable; the
    // daemon refuses it for the workspace's own agent.
    let scratch = start(&["--in", "4", "--mode", "chat", "--disposable"]).unwrap();
    assert!(scratch.creation.disposable);
    // A positional issue reaches the start, which refuses a repository.
    let on_issue = start(&["37", "--in", "4"]).unwrap();
    assert_eq!(
        on_issue
            .repository
            .as_ref()
            .map(ToString::to_string)
            .as_deref(),
        Some("37")
    );
    assert_eq!(on_issue.in_workspace, Some(Some("4".into())));
    // The mode alone decides the kind of space.
    for refused in [
        &["--chat"][..],
        &["--worktree"],
        &["--as-chat", "--fork"],
        &["--in", "4", "--base", "main"],
        &["--restore", "c1"],
    ] {
        assert!(start(refused).is_err(), "{refused:?}");
    }
}

#[test]
fn a_kept_move_narrows_to_a_checkpoint_of_one_space() {
    let parse = |args: &[&str]| Cli::try_parse_from(["shoal", "move"].iter().chain(args));
    assert!(parse(&["4", "--keep", "--checkpoint", "3", "-o", "f"]).is_ok());
    assert!(parse(&["4", "--checkpoint", "3", "-o", "f"]).is_err());
    let all = ["--repo", "app", "--all", "--keep", "-o", "d"];
    assert!(parse(&all).is_ok());
    assert!(parse(&[&all[..], &["--checkpoint", "3"]].concat()).is_err());
}

#[test]
fn each_short_flag_stands_for_one_long_flag_everywhere() {
    let mut root = <Cli as clap::CommandFactory>::command();
    // Checks every command, deferred arguments included: two flags of one
    // command never share a letter.
    root.clone().debug_assert();
    let _ = root.render_usage();
    let mut commands = built_in_commands(&root, &[]);
    commands.push((Vec::new(), root));
    // Shoal runs the hidden commands and flags; people do not type them.
    let hidden: BTreeSet<_> = (commands.iter())
        .filter(|(_, command)| command.is_hide_set())
        .map(|(path, _)| path.clone())
        .collect();
    let mut longs_of = BTreeMap::<char, BTreeSet<&str>>::new();
    let mut shorts_of = BTreeMap::<&str, BTreeSet<Option<char>>>::new();
    for (path, command) in &commands {
        let typed = !(1..=path.len()).any(|end| hidden.contains(&path[..end]));
        for arg in command.get_arguments() {
            let Some(long) = arg.get_long() else { continue };
            if let Some(short) = arg.get_short() {
                longs_of.entry(short).or_default().insert(long);
            }
            if typed && !arg.is_hide_set() {
                shorts_of.entry(long).or_default().insert(arg.get_short());
            }
        }
    }
    let shared: Vec<_> = longs_of
        .iter()
        .filter(|(_, longs)| longs.len() > 1)
        .collect();
    assert!(
        shared.is_empty(),
        "letters with several long flags: {shared:?}"
    );
    let partial: Vec<_> = (shorts_of.iter())
        .filter(|(_, shorts)| shorts.len() > 1)
        .collect();
    assert!(
        partial.is_empty(),
        "flags without their letter in some commands: {partial:?}"
    );
}

/// The groups that declare their own conflict with `--pr` and `--issue`.
const GROUPS_REFUSING_ITEMS: [&str; 1] = ["PostArgs"];

#[test]
fn the_item_flags_refuse_another_target_of_the_command() {
    let parse = |args: &[&str]| Cli::try_parse_from(["shoal"].iter().chain(args));
    for refused in [
        &["send", "--pr", "21", "--wait", "3.1", "text"][..],
        &["approvals", "--pr", "21", "--approve"],
        &["branch", "delete", "--repo", "app", "--pr", "21", "main"],
        &["ci", "run", "ci.yml", "--repo", "app", "--issue", "4117"],
        &["files", "rm", "--all", "--issue", "4117", "--yes"],
        &["files", "rm", "--all", "--id", "4", "--yes"],
        &["alert", "list", "--all", "--issue", "4117"],
        &["pr", "close", "21", "--space", "3", "--repo", "other"],
    ] {
        assert!(parse(refused).is_err(), "{refused:?} parsed");
    }
    for taken in [
        &["approvals", "--pr", "21"][..],
        &["branch", "delete", "--pr", "21", "main"],
        &["set", "--request-name", "--pr", "21"],
    ] {
        assert!(parse(taken).is_ok(), "{taken:?} was refused");
    }
}

#[test]
fn the_item_flags_conflict_with_what_their_space_argument_conflicts_with() {
    let root = <Cli as clap::CommandFactory>::command();
    let mut unguarded = Vec::new();
    for (path, command) in built_in_commands(&root, &[]) {
        if !command
            .get_groups()
            .any(|group| group.get_id() == "ItemSpace")
        {
            continue;
        }
        let named = |id: &str| command.get_arguments().find(|arg| arg.get_id() == id);
        let (Some(pr), Some(issue)) = (named("pr"), named("issue")) else {
            continue;
        };
        let spaces: Vec<_> = (command.get_arguments())
            .filter(|arg| {
                ["space", "spaces", "workspace", "target"].contains(&arg.get_id().as_str())
            })
            .collect();
        let conflict = |a: &clap::Arg, b: &clap::Arg| {
            let lists = |of: &clap::Arg, other: &clap::Arg| {
                (command.get_arg_conflicts_with(of).iter())
                    .any(|arg| arg.get_id() == other.get_id())
            };
            lists(a, b) || lists(b, a)
        };
        // A group's own conflicts, such as send's post options', do not
        // show through clap's getters; their commands' parse tests cover them.
        let grouped: Vec<_> = (command.get_groups())
            .filter(|group| GROUPS_REFUSING_ITEMS.contains(&group.get_id().as_str()))
            .flat_map(|group| group.get_args().cloned())
            .collect();
        for arg in command.get_arguments() {
            if grouped.contains(arg.get_id()) {
                continue;
            }
            let flags_or_space = [pr, issue]
                .iter()
                .chain(&spaces)
                .any(|own| own.get_id() == arg.get_id());
            let against_space = spaces.iter().any(|space| conflict(arg, space));
            if !flags_or_space && against_space && !(conflict(arg, pr) && conflict(arg, issue)) {
                unguarded.push(format!("{} --{}", path.join(" "), arg.get_id()));
            }
        }
    }
    assert!(
        unguarded.is_empty(),
        "arguments that refuse the space argument but take --pr or --issue: {unguarded:?}"
    );
}

#[test]
fn interrupt_accepts_space_selectors_and_rejects_stop_options() {
    let parse = |args: &[&str]| Cli::try_parse_from(["shoal", "interrupt"].iter().chain(args));
    let parsed = parse(&["s12", "s13"]).unwrap();
    let Some(Command::Lifecycle(LifecycleCommand::Interrupt(args))) = parsed.command else {
        panic!("expected interrupt");
    };
    assert_eq!(args.space.len(), 2);
    parse(&[]).unwrap();
    parse(&["--issue", "42"]).unwrap();
    parse(&["--pr", "21"]).unwrap();
    for flag in [
        "--all",
        "--machine",
        "--yes",
        "--skip-children",
        "--processes",
        "--leftovers",
    ] {
        assert!(parse(&[flag]).is_err(), "{flag}");
    }
    assert!(Cli::try_parse_from(["shoal", "stop", "--interrupt"]).is_err());
}

#[test]
fn machine_without_a_value_names_this_machine() {
    use shoal_protocol::hub::MachineSelector;
    let machines = |args: &[&str]| {
        let parsed = Cli::try_parse_from(["shoal", "stop"].iter().chain(args)).unwrap();
        let Some(Command::Lifecycle(LifecycleCommand::Stop(stop))) = parsed.command else {
            panic!("expected stop");
        };
        stop.targets.machines
    };
    assert_eq!(machines(&["--machine"]), [MachineSelector::This]);
    assert_eq!(
        machines(&["--machine", "desk", "--machine"]),
        [MachineSelector::Named("desk".into()), MachineSelector::This]
    );
    let paused = Cli::try_parse_from(["shoal", "pause", "--machine"]).unwrap();
    let Some(Command::Sessions(SessionsCommand::Pause(pause))) = paused.command else {
        panic!("expected pause");
    };
    assert_eq!(pause.machine, Some(MachineSelector::This));
}

#[test]
fn machine_cleanup_asks_for_admin_only_for_shared_caches() {
    for option in ["--dry-run", "--yes"] {
        let parse = |resource| {
            Cli::try_parse_from([
                "shoal",
                "cleanup",
                resource,
                "--machine",
                "m2",
                "--repo",
                "app",
                option,
            ])
            .unwrap()
            .command
            .unwrap()
        };
        let outputs = parse("outputs");
        assert_eq!(outputs.permission(), None);
        assert!(outputs.needs_scope_token());
        let caches = parse("caches");
        assert_eq!(caches.permission(), Some(PermissionKey::Admin));
        assert_eq!(caches.repository(), None);
    }
}

#[test]
fn machine_listings_keep_filters_and_reject_space_targets() {
    let parse = |args: &[&str]| Cli::try_parse_from(["shoal"].iter().chain(args));
    for args in [
        &["queue", "--machine", "m2", "--repo", "app"][..],
        &["queue", "start", "s1", "--machine", "m2"],
        &["leases", "port", "--machine", "m2", "--all"],
        &["log", "--machine", "m2", "--all", "--follow"],
        &["alert", "list", "--machine", "m2", "--follow"],
        &["alert", "list", "--machine", "--all", "--unread"],
    ] {
        parse(args).unwrap();
    }
    for args in [
        &["queue", "--machine", "m2", "start", "s1"][..],
        &["leases", "--machine", "m2", "--space", "s1"],
        &["log", "--machine", "m2", "s1"],
        &["alert", "list", "--machine", "m2", "--space", "s1"],
        &["log", "--machine", "m2", "--issue", "1"],
    ] {
        assert_eq!(
            parse(args).unwrap_err().kind(),
            clap::error::ErrorKind::ArgumentConflict,
            "{args:?}"
        );
    }
}

#[test]
fn demos_open_by_name_and_bare_demo_shows_group_help() {
    use crate::cli::args::sessions::{DemoCommand, DemoOpenArgs, SessionsCommand};
    use clap::error::ErrorKind;

    let opened = Cli::try_parse_from(["shoal", "demo", "open", "ios", "-w", "s3"]).unwrap();
    let Some(Command::Sessions(SessionsCommand::Demo {
        command: Some(DemoCommand::Open(DemoOpenArgs {
            name, workspace, ..
        })),
        ..
    })) = opened.command
    else {
        panic!("{opened:?}");
    };
    assert_eq!(name.as_deref(), Some("ios"));
    assert!(workspace.is_some());
    let bare = Cli::try_parse_from(["shoal", "demo"]).unwrap();
    assert_eq!(
        crate::cli::commands::group_help_path(bare.command.as_ref()),
        Some(&["demo"][..])
    );
    let refused = Cli::try_parse_from(["shoal", "demo", "ios"]).err();
    assert_eq!(
        refused.map(|error| error.kind()),
        Some(ErrorKind::InvalidSubcommand)
    );
}
