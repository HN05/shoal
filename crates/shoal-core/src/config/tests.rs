use super::*;
use crate::test_support::write_beside_global_config;
use shoal_protocol::keep_awake::KeepAwake;

const TEMPLATE: &str = include_str!("../../configs/default.toml");

impl Config {
    fn effective(&self, repo: &RepoConfig) -> Result<Effective> {
        self.resolve_over(
            self.global_layers(),
            &ConfigLayers {
                worktree_file: repo.clone(),
                ..Default::default()
            },
        )
    }
}

#[test]
fn global_git_profile_selections_must_name_defined_profiles() {
    let paths = Paths::for_test("/home/test");
    let profiles = "[machine.git_profiles.agent]\nuser.email = 'agent@example.invalid'\n";
    for key in ["git_profile", "agents.git_profile"] {
        assert!(Config::parse(&format!("{key} = 'agent'\n{profiles}"), &paths).is_ok());
        assert!(Config::parse(&format!("{key} = 'missing'\n{profiles}"), &paths).is_err());
    }
    assert!(crate::config::repo::parse("[agents]\ngit_profile = 'bad name'").is_err());
}

#[test]
fn additional_hook_paths_are_validated_in_global_config() {
    let paths = Paths::for_test("/home/test");
    for &kind in crate::config::hooks::HookKind::ALL {
        let key = kind.key();
        assert!(Config::parse(&format!("{key} = 'scripts/hook'"), &paths).is_ok());
        assert!(Config::parse(&format!("{key} = ' '"), &paths).is_err());
        assert!(Config::parse(&format!(r#"{key} = "a\u0000b""#), &paths).is_err());
    }
}

#[test]
fn every_file_in_configs_is_packaged_under_its_stem() {
    let package = std::env::var_os("CARGO_MANIFEST_DIR").expect("no CARGO_MANIFEST_DIR");
    let mut files: Vec<(String, String)> = std::fs::read_dir(Path::new(&package).join("configs"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension == "toml")
        })
        .map(|path| {
            let name = path.file_stem().unwrap().to_str().unwrap().to_owned();
            (name, std::fs::read_to_string(&path).unwrap())
        })
        .collect();
    files.sort();
    let mut packaged: Vec<_> = PACKAGED
        .iter()
        .map(|&(name, text)| (name.to_owned(), text.to_owned()))
        .collect();
    packaged.sort();
    let names = |configs: &[(String, String)]| -> Vec<String> {
        configs.iter().map(|(name, _)| name.clone()).collect()
    };
    assert_eq!(names(&packaged), names(&files));
    assert!(
        packaged == files,
        "a packaged config's text differs from its file"
    );
    // `shoal config` takes the names as values.
    for name in names(&packaged) {
        assert!(
            !name.is_empty()
                && name
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_'),
            "config names must contain only ASCII letters, digits, hyphens or underscores: {name}"
        );
    }
}

#[test]
fn the_template_sets_nothing() {
    let names: Vec<_> = PACKAGED.iter().map(|(name, _)| name).collect();
    assert!(PACKAGED.contains(&("default", TEMPLATE)), "{names:?}");
    // Each setting stays commented out, so every release's defaults apply.
    let written: toml::Table = toml::from_str(TEMPLATE).unwrap();
    assert!(written.is_empty(), "the template sets {written}");
}

#[test]
fn every_setting_the_template_shows_is_valid() {
    let paths = Paths::for_test("/home/test");
    for (name, text) in PACKAGED {
        Config::parse(text, &paths)
            .unwrap_or_else(|error| panic!("invalid packaged config {name}: {error:#}"));
    }
    let enabled: String = TEMPLATE
        .lines()
        .map(|line| match line.strip_prefix("# ") {
            Some(setting) if setting.starts_with('[') || setting.contains(" = ") => {
                format!("{setting}\n")
            }
            _ => format!("{line}\n"),
        })
        .collect();
    let config = Config::parse(&enabled, &paths).unwrap();
    assert_eq!(
        config.repository.agents.default,
        "codex".parse::<crate::agent::Agent>().ok()
    );
    assert!(config.machine.simulators.profiles.contains_key("phone"));
    assert!(config.repository.resource_pools.contains_key("devices"));
}

#[test]
fn machine_limits_accept_dynamic_and_numbers_from_zero() {
    for (value, expected) in [
        ("'dynamic'", MachineLimit::Dynamic),
        ("0", MachineLimit::Fixed(0)),
        ("3", MachineLimit::Fixed(3)),
    ] {
        let text = format!("[machine]\nmax_heavy_agents = {value}\nmax_jobs = {value}");
        let config = Config::from_toml(&text).unwrap();
        assert_eq!(config.machine.max_heavy_agents, expected);
        assert_eq!(config.machine.max_jobs, expected);
    }
    for value in ["'none'", "'unlimited'", "-1", "'automatic'"] {
        for key in ["max_heavy_agents", "max_jobs"] {
            let error = Config::from_toml(&format!("[machine]\n{key} = {value}")).unwrap_err();
            assert!(
                format!("{error:#}").contains("'dynamic' or a number"),
                "{error:#}"
            );
        }
    }
}

#[test]
fn repository_limits_accept_dynamic_fixed_and_unlimited_values() {
    for (value, expected) in [
        ("'dynamic'", RunLimit::Dynamic),
        ("'none'", RunLimit::Unlimited),
        ("'unlimited'", RunLimit::Unlimited),
        ("3", RunLimit::Fixed(std::num::NonZeroU32::new(3).unwrap())),
    ] {
        let config = Config::from_toml(&format!("agents.max_heavy_running = {value}")).unwrap();
        assert_eq!(config.repository.agents.max_heavy_running, Some(expected));
    }
    for value in ["0", "'automatic'"] {
        assert!(Config::from_toml(&format!("agents.max_heavy_running = {value}")).is_err());
    }
}

#[test]
fn load_sets_overload_defaults_on_the_machine_only() {
    let paths = Paths::for_test("/home/test");
    let config = Config::parse(
        "[machine]\nload = 'light'\n[machine.overload.memory]\nused_percent = 85",
        &paths,
    )
    .unwrap();
    let balanced = overload::Overload::default();
    let overload = &config.machine.overload;
    assert!(overload.warning.cpu_used_percent < balanced.warning.cpu_used_percent);
    assert!(overload.recovery.memory_used_percent < balanced.recovery.memory_used_percent);
    assert_eq!(overload.memory.used_percent, 85);
    assert!(Config::parse("[machine]\nload = 'heavy'", &paths).is_err());
    assert!(Config::parse("load = 'light'", &paths).is_err());
    assert!(crate::config::repo::parse("load = 'full'").is_err());
}

#[test]
fn keep_awake_is_a_machine_setting() {
    let paths = Paths::for_test("/home/test");
    let machine = Config::parse("[machine]\nkeep_awake = 'handover'", &paths)
        .unwrap()
        .machine;
    assert_eq!(machine.keep_awake, KeepAwake::Handover);
    assert!(crate::config::repo::parse("keep_awake = 'work'").is_err());
}

#[test]
fn the_daemon_log_levels_are_machine_settings() {
    use crate::config::daemon_log::LogLevel;
    let paths = Paths::for_test("/home/test");
    let text = "[machine.log]\nlevel = 'debug'\ndependencies = 'off'";
    let log = Config::parse(text, &paths).unwrap().machine.log;
    assert_eq!(
        (log.level, log.dependencies),
        (LogLevel::Debug, LogLevel::Off)
    );
    assert!(Config::parse("[machine.log]\nlevel = 'verbose'", &paths).is_err());
}

#[test]
fn cleanup_policies_can_be_disabled_and_typos_are_rejected() {
    assert_eq!(
        Config::from_toml("[cleanup.pr]\nenabled=false")
            .unwrap()
            .repository
            .cleanup
            .pr
            .enabled,
        Some(false)
    );
    assert!(Config::from_toml("[cleanup.pr]\nenabld=false").is_err());
    let config = Config::from_toml("[cleanup.auto]\nenabled = false\nidle_minutes = 30\n").unwrap();
    assert_eq!(config.repository.cleanup.auto.enabled, Some(false));
    assert_eq!(config.repository.cleanup.auto.idle_minutes, Some(30));
    assert!(Config::from_toml("[auto_cleanpu]\nenabled = false").is_err());
}

#[test]
fn repository_values_win_over_global_cleanup_policy() {
    let global = Config::from_toml("[cleanup.auto]\nenabled = false\nidle_minutes = 30\n").unwrap();
    let repo =
        repo::parse("[cleanup.auto]\nenabled = true\n[cleanup.pr]\nenabled = false\n").unwrap();
    let effective = global.effective(&repo).unwrap();
    assert_eq!(
        effective.cleanup.auto.delay(),
        Some(Duration::from_secs(1800))
    );
    assert!(!effective.cleanup.pr.enabled);
    let repo = repo::parse("[cleanup.auto]\nidle_minutes = 5\n").unwrap();
    let effective = global.effective(&repo).unwrap();
    assert_eq!(effective.cleanup.auto.delay(), None);
    assert_eq!(effective.cleanup.auto.idle_minutes, 5);
    assert!(effective.cleanup.pr.enabled);
}

#[test]
fn agent_defaults_come_from_the_repository_before_the_global_config() {
    let global = Config::from_toml("agents.default = 'claude'\n").unwrap();
    let repo = repo::parse("agents.default = 'codex'\n").unwrap();
    let effective = global.effective(&repo).unwrap();
    assert_eq!(
        effective.agents.default,
        "codex".parse::<crate::agent::Agent>().ok()
    );
    let repo = repo::parse("").unwrap();
    let effective = global.effective(&repo).unwrap();
    assert_eq!(
        effective.agents.default,
        "claude".parse::<crate::agent::Agent>().ok()
    );
    let effective = Config::default().effective(&repo).unwrap();
    assert_eq!(effective.agents.default, None);
}

#[test]
fn launch_profiles_run_with_their_base_tool_as_a_repository_sets_it() {
    let global = Config::from_toml(
        "[agents.profiles.claude-direct]\nbase = 'claude'\nenv_remove = ['ANTHROPIC_BASE_URL']\n",
    )
    .unwrap();
    let repo =
        repo::parse("[agents.profiles.claude]\ncommand = ['claude', '--verbose']\n").unwrap();
    let effective = global.effective(&repo).unwrap();
    assert!(crate::ai::agents(&effective.tools).any(|agent| agent == "claude-direct"));
    assert_eq!(
        effective.integration(&"claude-direct".into()),
        crate::ai::IntegrationKind::Claude
    );
    assert_eq!(
        effective.launchers["claude-direct"],
        ["claude", "--verbose"]
    );
    let direct = effective.launch(&"claude-direct".into());
    assert_eq!(
        direct.arguments,
        effective.launch(&"claude".into()).arguments
    );
    assert!(
        direct.environment.remove.contains("ANTHROPIC_BASE_URL"),
        "{:?}",
        direct.environment.remove
    );
    assert_eq!(
        effective.launch(&"claude".into()).environment,
        Default::default()
    );
    assert_eq!(effective.launch(&"undefined".into()), &Default::default());
}

#[test]
fn port_range_layers_per_bound_and_must_stay_nonempty() {
    let global = Config::from_toml("[ports]\nstart = 3000\nend = 3100\n").unwrap();
    let repo = repo::parse("[ports]\nstart = 3050\n[ports.web]\nport = 8080\n").unwrap();
    let ports = global.effective(&repo).unwrap().into_settings().ports;
    assert_eq!((ports.start, ports.end), (3050, 3100));
    let ports = global
        .effective(&RepoConfig::default())
        .unwrap()
        .into_settings()
        .ports;
    assert_eq!((ports.start, ports.end), (3000, 3100));
    let repo = repo::parse("[ports]\nend = 2000\n").unwrap();
    assert!(global.effective(&repo).is_err());
    for text in ["[ports]\nstart = 0\n", "[ports]\nstart = 5\nend = 4\n"] {
        assert!(repo::parse(text).is_err(), "{text}");
    }
}

#[test]
fn root_directory_defaults_and_validates_explicit_paths() {
    let paths = Paths::for_test("/home/test");
    assert_eq!(
        Config::default().root_dir(&paths).unwrap(),
        PathBuf::from("/home/test/shoal")
    );
    for (value, expected) in [
        ("~/Projects/repos", "/home/test/Projects/repos"),
        ("/external/repos", "/external/repos"),
    ] {
        let config = Config::from_toml(&format!("[machine]\nroot_dir = {value:?}")).unwrap();
        assert_eq!(config.root_dir(&paths).unwrap(), PathBuf::from(expected));
    }
    for value in ["", "relative/repos", "~someone/repos"] {
        let config = Config::from_toml(&format!("[machine]\nroot_dir = {value:?}")).unwrap();
        assert!(config.root_dir(&paths).is_err());
    }
    assert!(Config::from_toml("repositories_dir = \"~/old\"").is_err());
}

#[test]
fn done_cleanup_can_be_overridden_per_repository() {
    let enabled =
        |global: &Config, repo: &RepoConfig| global.effective(repo).unwrap().cleanup.done.enabled;
    let global = Config::from_toml("[cleanup.done]\nenabled = false\n").unwrap();
    assert!(!enabled(&global, &RepoConfig::default()));
    let repo = repo::parse("[cleanup.done]\nenabled = true\n").unwrap();
    assert!(enabled(&global, &repo));
    assert!(Config::from_toml("[cleanup.done]\nenabled = 'yes'").is_err());
    assert!(Config::from_toml("[done]\ncleanup = false").is_err());
}

#[test]
fn environment_entries_validate_in_global_and_repository_config() {
    let paths = Paths::for_test("/home/test");
    for text in [
        "[env]\nSESSION = '{worktree}'\nempty = ''\n_1 = '$HOME $(false)'",
        "[env]\nPATH = '/custom/bin'",
    ] {
        assert!(Config::parse(text, &paths).is_ok(), "{text}");
        assert!(repo::parse(text).is_ok(), "{text}");
    }
    for text in [
        "[env]\nSHOAL_SCOPE_TOKEN = 'bad'",
        "[env]\nSHOAL_PORT_WEB = 'bad'",
        "[env]\n'bad=name' = 'bad'",
        "[env]\n'' = 'bad'",
        "[env]\n'1BAD' = 'bad'",
        "[env]\n'BAD-NAME' = 'bad'",
        "[env]\nBAD = 1",
        "[env]\nBAD = false",
        r#"[env]
BAD = "a\u0000b""#,
    ] {
        assert!(Config::parse(text, &paths).is_err(), "{text}");
        assert!(repo::parse(text).is_err(), "{text}");
    }
}

#[test]
fn agent_directories_are_absolute_or_under_home() {
    for valid in ["agents.dirs = ['/tmp', '~/cache']", "agents.dirs = []"] {
        repo::parse(valid).unwrap();
    }
    for invalid in ["relative", "~someone/cache", ""] {
        let error = repo::parse(&format!("agents.dirs = [{invalid:?}]")).unwrap_err();
        assert!(format!("{error:#}").contains("agents.dirs"), "{error:#}");
    }
}

#[test]
fn an_empty_repository_env_remove_keeps_every_variable() {
    let global =
        Config::from_toml("[agents.profiles.claude]\nenv_remove = ['ANTHROPIC_API_KEY']\n")
            .unwrap();
    let removed = |repo: &str| {
        global
            .effective(&repo::parse(repo).unwrap())
            .unwrap()
            .launch(&"claude".into())
            .environment
            .remove
            .contains("ANTHROPIC_API_KEY")
    };
    assert!(removed(""));
    assert!(!removed("[agents.profiles.claude]\nenv_remove = []\n"));
}

#[test]
fn a_launch_prefers_requested_values_then_the_profile_then_shared_defaults() {
    use crate::agent::ModelChoice;
    let global = Config::from_toml(
        "[agents]\ndefault = 'codex'\neffort = 'xhigh'\n[agents.profiles.codex]\nmodel = 'gpt'\n[agents.profiles.claude]\neffort = 'medium'\n",
    )
    .unwrap();
    let effective = global.effective(&RepoConfig::default()).unwrap();
    let choice = |model: &str, effort: &str| ModelChoice {
        model: Some(model.to_owned()),
        effort: Some(effort.to_owned()),
    };
    assert_eq!(
        effective.model(&"codex".into(), Default::default()),
        choice("gpt", "xhigh")
    );
    assert_eq!(
        effective.model(&"claude".into(), Default::default()),
        ModelChoice {
            model: None,
            effort: Some("medium".into()),
        }
    );
    let requested = ModelChoice {
        model: Some("o9".into()),
        effort: None,
    };
    assert_eq!(
        effective.model(&"codex".into(), requested),
        choice("o9", "xhigh")
    );
    assert!(effective.model(&"pi".into(), Default::default()).is_empty());
    let paths = Paths::for_test("/home/test");
    assert!(Config::parse("[agents]\nmodel = ''\n", &paths).is_err());
}

#[test]
fn a_launch_focuses_as_its_mode_then_the_terminal_says() {
    use crate::config::modes::ModeName;
    let focus = |global: &str, mode: ModeName| {
        let global = Config::from_toml(global).unwrap();
        global
            .effective(&RepoConfig::default())
            .unwrap()
            .focus(&mode)
    };
    assert_eq!(focus("", ModeName::DEFAULT), None);
    let unfocused = "terminal.focus = false\n";
    assert_eq!(focus(unfocused, ModeName::DEFAULT), Some(false));
    assert_eq!(focus(unfocused, ModeName::CHAT), Some(true));
    assert_eq!(focus(unfocused, ModeName::CONFIGURE), Some(true));
    let background_plans = "terminal.focus = true\n[modes.plan]\nfocus = false\n";
    assert_eq!(focus(background_plans, ModeName::PLAN), Some(false));
    assert_eq!(focus(background_plans, ModeName::DEFAULT), Some(true));
}

#[test]
fn only_a_mode_that_sets_idle_wake_minutes_wakes_its_idle_agents() {
    use crate::config::modes::ModeName;
    let minutes = |global: &str, name: ModeName| {
        let global = Config::from_toml(global).unwrap();
        let effective = global.effective(&RepoConfig::default()).unwrap();
        effective.idle_wake_minutes(&name)
    };
    assert_eq!(minutes("", ModeName::DEFAULT), Some(60));
    assert_eq!(minutes("", ModeName::CHAT), None);
    assert_eq!(minutes("", "triage".into()), None);
    assert_eq!(minutes("", ModeName::CONFIGURE), None);
    let changed = "[modes.worker]\nidle_wake_minutes = 15\n[modes.chat]\nidle_wake_minutes = 5\n";
    assert_eq!(minutes(changed, ModeName::DEFAULT), Some(15));
    assert_eq!(minutes(changed, ModeName::CHAT), Some(5));
    let off = "[modes.worker]\nidle_wake_minutes = 0\n";
    assert_eq!(minutes(off, ModeName::DEFAULT), None);
    let rules = "[modes.worker]\nrules = ['work']\n";
    assert_eq!(minutes(rules, ModeName::DEFAULT), Some(60));
    let paths = Paths::for_test("/home/test");
    let long = "[modes.worker]\nidle_wake_minutes = 525601\n";
    assert!(Config::parse(long, &paths).is_err());
}

#[test]
fn a_global_mode_may_name_a_rule_only_its_file_defines() {
    let home = tempfile::tempdir().unwrap();
    let paths = Paths::for_test(home.path());
    write_beside_global_config(
        &paths,
        "config.toml",
        "[modes.triage]\nrules = ['triage']\n",
    );
    write_beside_global_config(&paths, "rules/triage.md", "Label it.");
    // The file's text stays out of the config `config set` writes back.
    let written = Config::load(&paths).unwrap();
    assert!(!written.repository.rules.contains_key("triage"));
    written.tools().unwrap();
    let settings = Config::load_with_templates(&paths)
        .unwrap()
        .resolve(&Default::default())
        .unwrap();
    assert_eq!(settings.rules["triage"].text, "Label it.");
    let rules = Config::path(&paths).parent().unwrap().join("rules");
    std::fs::remove_file(rules.join("triage.md")).unwrap();
    let recovered = Config::load(&paths).unwrap();
    assert_eq!(recovered.diagnostics.len(), 1);
    assert_eq!(
        recovered.diagnostics[0].setting,
        ["modes", "triage", "rules"]
    );
}

#[test]
fn a_snapshot_resolves_with_the_template_files_beside_its_file() {
    let home = tempfile::tempdir().unwrap();
    let paths = Paths::for_test(home.path());
    write_beside_global_config(&paths, "config.toml", "[review]\nunit = 'commit'\n");
    let snapshot = Config::load(&paths).unwrap();
    write_beside_global_config(&paths, "config.toml", "[review]\nunit = 'pr'\n");
    write_beside_global_config(&paths, "rules/review.md", "Follow the brief.");
    let settings = snapshot
        .resolve_with_template_files(&Default::default(), &paths)
        .unwrap();
    assert_eq!(settings.rules["review"].text, "Follow the brief.");
    assert_eq!(settings.review.unit, repo::ReviewUnit::Commit);
    let plain = snapshot.resolve(&Default::default()).unwrap();
    assert_eq!(plain.rules["review"].text, include_str!("rules/review.md"));
}

#[test]
fn the_runner_takes_its_settings_and_refuses_labels_it_cannot_register() {
    let config =
        Config::from_toml("[runner]\nenabled = true\nlabels = ['rust']\npermit = 'builds'")
            .unwrap();
    let settings = Config::default().effective(&config.repository).unwrap();
    assert!(settings.runner.enabled);
    assert_eq!(settings.runner.labels, ["rust"]);
    assert_eq!(settings.runner.permit.as_deref(), Some("builds"));
    for labels in ["", "''", "'two words'", "'a,b'", "'shoal:host'", "'{cpu}'"] {
        let config = Config::from_toml(&format!("runner.labels = [{labels}]")).unwrap();
        let error = config.repository.validate().unwrap_err().to_string();
        assert!(error.contains("runner.labels"), "{error}");
    }
}

#[test]
fn no_config_layer_or_file_defines_the_root_or_system_mode() {
    for mode in ["root", "system"] {
        let home = tempfile::tempdir().unwrap();
        let paths = Paths::for_test(home.path());
        for config in [
            format!("[modes.{mode}]\nrules = ['work']\n"),
            format!("[modes.{mode}]\n"),
        ] {
            assert!(Config::parse(&config, &paths).is_err(), "{config}");
            assert!(crate::config::repo::parse(&config).is_err(), "{config}");
        }
        write_beside_global_config(&paths, "config.toml", "");
        write_beside_global_config(&paths, &format!("modes/{mode}.md"), "Write anything.");
        let config = Config::load(&paths).unwrap();
        assert_eq!(config.diagnostics.len(), 1);
        assert!(
            config.diagnostics[0]
                .file
                .ends_with(format!("modes/{mode}.md"))
        );
        assert!(matches!(
            check::check(&paths, &Default::default()).files[1].outcome,
            shoal_protocol::config::check::Outcome::Invalid { .. }
        ));
    }
}

#[test]
fn only_the_global_config_starts_a_mode_without_a_repository() {
    let paths = Paths::for_test("/home/test");
    let mode = "[modes.manage]\nworktree = false\nrepository = false\n";
    assert!(Config::parse(mode, &paths).is_ok());
    let error = crate::config::repo::parse(mode).unwrap_err().to_string();
    assert!(error.contains("modes.manage.repository"), "{error}");
    assert!(crate::config::repo::parse("[modes.manage]\nworktree = false\n").is_ok());
}

#[test]
fn the_hub_forwards_a_path_to_the_longest_prefix_that_covers_it() {
    let config = Config::from_toml(
        "[machine.hub.forward]\n\"/quay/\" = \"127.0.0.1:8080\"\n\"/quay/api/\" = \"127.0.0.1:8081\"\n",
    )
    .unwrap();
    let hub = &config.machine.hub;
    let port = |path| hub.forwarded(path).map(|(_, address)| address.port());
    assert_eq!(port("/quay/api/boards"), Some(8081));
    assert_eq!(port("/quay/board"), Some(8080));
    assert_eq!(port("/hub"), None);
    assert!(Config::from_toml("[machine.hub.forward]\n\"quay\" = \"127.0.0.1:1\"\n").is_err());
}

#[test]
fn profiles_inherit_layered_commands_and_environment_before_shared_defaults() {
    let global = Config::from_toml(
        "[agents]\ncommand = ['global']\nresume_command = ['resume']\nenabled = false\n\
         env = { A = 'global', B = 'shared', C = 'remove' }\nenv_remove = ['D']\n\
         [agents.profiles.claude]\nenabled = true\ncommand = ['specific']\n\
         [agents.profiles.work]\nbase = 'claude'\nenv_remove = ['C']\nenv.D = 'set'\n\
         [agents.profiles.child]\nbase = 'work'\nenv.B = 'child'\n\
         [agents.profiles.notes]\nskill_dir = '/skills'",
    )
    .unwrap();
    let worktree = repo::parse(
        "[agents]\ncommand = ['shared']\nenv.A = 'repo'\n\
         [agents.profiles.work]\nresume_command = ['continue']\nenv.E = 'extra'\n\
         [agents.profiles.child]\nenv_remove = ['B']\nenv.B = 'kept'",
    )
    .unwrap();
    let settings = global.effective(&worktree).unwrap();
    assert_eq!(settings.launchers["codex"], ["shared"]);
    assert_eq!(settings.launchers["child"], ["specific"]);
    assert_eq!(settings.resume_commands["codex"], ["resume"]);
    assert_eq!(settings.resume_commands["child"], ["continue"]);
    assert!(settings.turned_off(&"codex".into()));
    assert!(!settings.turned_off(&"child".into()));
    assert!(!settings.launchers.contains_key("notes"));
    assert!(!settings.resume_commands.contains_key("notes"));
    let env = &settings.launch(&"child".into()).environment;
    let values = env.values(Path::new("/home"));
    for (key, value) in [("A", "repo"), ("B", "kept"), ("D", "set"), ("E", "extra")] {
        assert_eq!(values[key], value, "{key}");
    }
    assert!(env.remove.contains("C"), "{env:?}");
    assert!(!env.remove.contains("D"), "{env:?}");
}

#[test]
fn a_shared_base_skips_its_target_and_skill_directories_and_rejects_cycles() {
    let config = Config::from_toml(
        "agents.base = 'claude'\n[agents.profiles.custom]\ncommand = ['custom']\n\
         [agents.profiles.notes]\nskill_dir = '/skills'",
    )
    .unwrap();
    let settings = config.resolve(&Default::default()).unwrap();
    assert_eq!(settings.launchers["claude"], ["claude"]);
    assert_eq!(settings.launchers["pi"], ["claude"]);
    assert_eq!(settings.launchers["custom"], ["custom"]);
    assert_eq!(
        settings.integration(&"custom".into()),
        crate::ai::IntegrationKind::Claude
    );
    assert!(!settings.launchers.contains_key("notes"));
    let cycle = repo::parse("agents.profiles.claude.base = 'pi'").unwrap();
    let error = format!("{:#}", config.effective(&cycle).unwrap_err());
    assert!(error.contains("cycle"), "{error}");
    for base in ["missing", "notes"] {
        let layer = repo::parse(&format!("agents.base = '{base}'")).unwrap();
        let error = format!("{:#}", config.effective(&layer).unwrap_err());
        assert!(error.contains("agents.base"), "{error}");
    }
}

#[test]
fn shared_launch_options_use_profile_validation() {
    for setting in [
        "command = []",
        "resume_command = ['']",
        "effort_args = ['missing']",
        "env_remove = ['CODEX_HOME']",
        "prompt_cache_minutes = 0",
        "proxy = 'missing'",
    ] {
        let global = Config::from_toml(&format!("[agents]\n{setting}")).unwrap();
        let error = format!(
            "{:#}",
            global
                .resolve_over(global.global_layers(), &Default::default())
                .unwrap_err()
        );
        assert!(error.contains("agents"), "{setting}: {error}");
    }
}

#[test]
fn machine_labels_keep_both_sources_and_reject_derived_names() -> Result<()> {
    use shoal_protocol::{
        config::repo::ConfigLayer,
        labels::{Labels, Source},
    };
    let paths = Paths::for_test("/home/test");
    let shared = Shared::parse("machine.labels = ['xcode', 'docker']", &paths)?;
    let config = Config::parse_over(
        "machine.labels = ['xcode', 'location=home']",
        &shared,
        &paths,
    )?;
    assert_eq!(
        config.machine.labels,
        Labels::from(["docker".into(), "xcode".into(), "location=home".into()])
    );
    assert_eq!(
        config.machine.label_sources.0["xcode"],
        [
            Source::Config(ConfigLayer::GlobalConfig),
            Source::Config(ConfigLayer::SharedConfig)
        ]
    );
    let error = Config::parse("machine.labels = ['offline']", &paths).unwrap_err();
    assert!(format!("{error:#}").contains("offline"), "{error:#}");
    Ok(())
}

#[test]
fn config_refuses_renamed_placeholders_wherever_it_fills_them_in() {
    for (text, setting) in [
        ("env.SESSION = '{workspace}'", "env.SESSION"),
        (
            "commands.show = ['echo', '{workspace_path}']",
            "command \"show\"",
        ),
        ("rules.worker.text = 'In {workspace}'", "rules.worker.text"),
        (
            "modes.plan.instructions = 'In {workspace}'",
            "modes.plan.instructions",
        ),
        (
            "agents.profiles.claude.command = ['claude', '{workspace}']",
            "agents.profiles.claude.command",
        ),
    ] {
        let error = format!("{:#}", super::repo::parse(text).unwrap_err());
        assert!(error.contains("which is now {worktree"), "{text}: {error}");
        assert!(error.contains(setting), "{text}: {error}");
    }
}
