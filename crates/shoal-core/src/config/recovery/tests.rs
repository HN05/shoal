use super::*;

#[test]
fn bad_fields_preserve_valid_siblings_and_original_positions() -> Result<()> {
    let text = "[sleep]\nenabled = false\nidle = 12\n[ports]\nstart = 'bad'\nend = 65000\n";
    let mut diagnostics = Vec::new();
    let mut sources = [Source::new(
        "config.toml".into(),
        text.into(),
        &mut diagnostics,
    )];
    let config = recover(&mut sources, &mut diagnostics, |sources| {
        sources[0].parse(super::super::repo::parse)
    })?;
    assert_eq!(config.sleep.enabled, Some(false), "{diagnostics:?}");
    assert_eq!(config.ports.end, Some(65000));
    assert_eq!(config.ports.start, None);
    assert_eq!(diagnostics.len(), 2, "{diagnostics:?}");
    assert_eq!(diagnostics[0].setting, ["sleep", "idle"]);
    assert_eq!(diagnostics[0].line, Some(3));
    assert!(diagnostics[0].reason.contains("is gone"), "{diagnostics:?}");
    assert_eq!(sources[0].original, text);
    Ok(())
}

#[test]
fn malformed_toml_skips_the_file() -> Result<()> {
    let mut diagnostics = Vec::new();
    let mut sources = [Source::new(
        "config.toml".into(),
        "[bad".into(),
        &mut diagnostics,
    )];
    recover(&mut sources, &mut diagnostics, |sources| {
        sources[0].parse(super::super::repo::parse)
    })?;
    assert_eq!(diagnostics.len(), 1);
    assert!(diagnostics[0].setting.is_empty());
    assert_eq!(diagnostics[0].line, Some(1));
    Ok(())
}

#[test]
fn a_broken_shared_file_keeps_the_machine_hub_running() -> Result<()> {
    let root = tempfile::tempdir()?;
    let paths = crate::paths::Paths::for_test(root.path());
    crate::test_support::write_global_config(&paths, "[machine.hub]\nenabled = true\n");
    let text = "[machine.agents.claude]\nskill_dir = '~/skills'\n[sleep]\nenabled = false\n";
    crate::test_support::write_beside_global_config(&paths, "shared.toml", text);
    let config = super::super::Config::load_settled(&paths)?;
    assert!(config.machine.hub.enabled, "{:?}", config.diagnostics);
    assert!(!config.global_settings()?.sleep.enabled);
    assert_eq!(config.diagnostics.len(), 1, "{:?}", config.diagnostics);
    let message = config
        .diagnostics
        .first()
        .context("missing diagnostic")?
        .message();
    assert!(message.contains("agents.profiles"), "{message}");
    assert_eq!(
        std::fs::read_to_string(super::super::Shared::path(&paths))?,
        text
    );
    let checked = super::super::check::check(&paths, &Default::default());
    assert!(matches!(
        checked.files.first().context("missing check")?.outcome,
        shoal_protocol::config::check::Outcome::Invalid { .. }
    ));
    Ok(())
}

#[test]
fn invalid_values_expose_lower_layers_including_permissions() -> Result<()> {
    let root = tempfile::tempdir()?;
    let paths = crate::paths::Paths::for_test(root.path());
    crate::test_support::write_beside_global_config(
        &paths,
        "shared.toml",
        "[sleep]\nenabled = false\n[permissions]\npush = 'direct'\n",
    );
    crate::test_support::write_global_config(
        &paths,
        "[sleep]\nenabled = 'invalid'\n[permissions]\npush = 'invalid'\n[ports]\nstart = 55000\n",
    );
    let config = super::super::Config::load(&paths)?;
    let effective = config.resolve(&Default::default())?;
    assert!(!effective.sleep.enabled, "{:?}", config.diagnostics);
    assert_eq!(effective.ports.start, 55000);
    let permissions = serde_json::to_value(effective.permissions)?;
    assert_eq!(permissions.get("push"), Some(&serde_json::json!("direct")));
    assert_eq!(config.diagnostics.len(), 2, "{:?}", config.diagnostics);
    Ok(())
}

#[test]
fn broken_references_and_sections_preserve_other_settings() -> Result<()> {
    let root = tempfile::tempdir()?;
    let paths = crate::paths::Paths::for_test(root.path());
    crate::test_support::write_global_config(
        &paths,
        "[machine]\nmax_jobs = { same_as = 'missing' }\n[machine.simulators.profiles.phone]\nruntime = 'iOS 27'\n[sleep]\nenabled = false\n[runner]\nenabled = true\ndefault_image = ''\n",
    );
    let config = super::super::Config::load(&paths)?;
    let settings = config.resolve(&Default::default())?;
    assert!(!settings.sleep.enabled);
    assert!(settings.runner.enabled);
    assert!(!settings.runner.default_image.is_empty());
    assert!(config.machine.simulators.profiles.is_empty());
    assert!(config.diagnostics.len() >= 3, "{:?}", config.diagnostics);
    Ok(())
}

#[test]
fn repository_combinations_fall_back_and_a_repair_applies_on_the_next_read() -> Result<()> {
    use super::super::{Config, repo};
    let root = tempfile::tempdir()?;
    let file = root.path().join(".shoal.toml");
    let invalid = "[ports]\nend = 4000\n[sleep]\nenabled = false\n[agents.profiles.custom]\nbase = 'missing'\n[permissions]\npush = 'bad'\n";
    std::fs::write(&file, invalid)?;
    let (worktree_file, worktree_template_files, diagnostics, _) = repo::read(root.path())?;
    let layers = repo::ConfigLayers {
        worktree_file,
        worktree_template_files,
        diagnostics,
        worktree_path: Some(file.clone()),
        ..Default::default()
    };
    let config = Config::default();
    let effective = config.resolve(&layers)?;
    assert!(!effective.sleep.enabled);
    assert_eq!(effective.ports.end, 65535);
    assert!(
        effective.diagnostics.len() >= 3,
        "{:?}",
        effective.diagnostics
    );
    assert_eq!(std::fs::read_to_string(&file)?, invalid);
    assert!(repo::parse(invalid).is_err());
    std::fs::write(&file, "[ports]\nend = 55000\n[sleep]\nenabled = false\n")?;
    let (worktree_file, worktree_template_files, diagnostics, _) = repo::read(root.path())?;
    let fixed = config.resolve(&repo::ConfigLayers {
        worktree_file,
        worktree_template_files,
        diagnostics,
        worktree_path: Some(file),
        ..Default::default()
    })?;
    assert_eq!(fixed.ports.end, 55000);
    assert!(fixed.diagnostics.is_empty(), "{:?}", fixed.diagnostics);
    Ok(())
}

proptest::proptest! {
    #![proptest_config(crate::test_support::properties::config())]
    #[test]
    fn recovery_preserves_valid_siblings(enabled in proptest::bool::ANY, port in 49152u16..=65535, unknown in "bad_[a-z]{1,8}") {
        let text = format!("[sleep]\nenabled = {enabled}\n{unknown} = true\n[ports]\nend = {port}\nstart = 'invalid'\n");
        let mut diagnostics = Vec::new();
        let mut sources = [Source::new("config.toml".into(), text.clone(), &mut diagnostics)];
        let config = recover(&mut sources, &mut diagnostics, |sources| sources[0].parse(super::super::repo::parse))
            .map_err(|error| proptest::test_runner::TestCaseError::fail(format!("{error:#}")))?;
        proptest::prop_assert_eq!(config.sleep.enabled, Some(enabled), "{:?}", diagnostics);
        proptest::prop_assert_eq!(config.ports.end, Some(port));
        proptest::prop_assert_eq!(&sources[0].original, &text);
        proptest::prop_assert_eq!(diagnostics.len(), 2, "{:?}", diagnostics);
    }
}

#[test]
fn an_invalid_template_file_does_not_block_startup_or_valid_templates() -> Result<()> {
    let root = tempfile::tempdir()?;
    let paths = crate::paths::Paths::for_test(root.path());
    crate::test_support::write_global_config(&paths, "[sleep]\nenabled = false\n");
    crate::test_support::write_beside_global_config(
        &paths,
        "modes/root.md",
        "Cannot configure this mode.",
    );
    crate::test_support::write_beside_global_config(
        &paths,
        "rules/testing.md",
        "Run focused tests.",
    );
    let config = super::super::Config::load_with_templates(&paths)?;
    assert_eq!(config.diagnostics.len(), 1, "{:?}", config.diagnostics);
    let settings = config.resolve(&Default::default())?;
    assert!(!settings.sleep.enabled);
    assert_eq!(
        settings
            .rules
            .get("testing")
            .context("missing valid rule")?
            .text,
        "Run focused tests."
    );
    assert!(
        config
            .diagnostics
            .first()
            .context("missing diagnostic")?
            .file
            .ends_with("modes/root.md")
    );
    Ok(())
}

#[test]
fn a_mode_or_rule_file_with_a_renamed_placeholder_is_refused() -> Result<()> {
    for file in ["modes/worker.md", "rules/testing.md"] {
        let root = tempfile::tempdir()?;
        let paths = crate::paths::Paths::for_test(root.path());
        crate::test_support::write_global_config(&paths, "");
        crate::test_support::write_beside_global_config(&paths, file, "Work in {workspace}.");
        let config = super::super::Config::load_with_templates(&paths)?;
        let [diagnostic] = config.diagnostics.as_slice() else {
            anyhow::bail!("{file}: {:?}", config.diagnostics);
        };
        assert!(diagnostic.file.ends_with(file), "{diagnostic:?}");
        assert!(diagnostic.reason.contains("{worktree}"), "{diagnostic:?}");
    }
    Ok(())
}

#[test]
fn a_repository_override_can_invalidate_a_reference_in_a_global_layer() -> Result<()> {
    let config = super::super::Config::from_toml(
        "[agents]\ncommand = ['custom', '{directory}']\nadd_dir = { same_as = 'command' }\n",
    )?;
    let layers = super::super::repo::ConfigLayers {
        worktree_file: super::super::repo::parse("[agents]\ncommand = ['custom']\n")?,
        ..Default::default()
    };
    let settings = config.resolve(&layers)?;
    assert!(
        settings
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.setting == ["agents", "add_dir"]),
        "{:?}",
        settings.diagnostics
    );
    config.stack(&layers)?.report()?;
    Ok(())
}

#[test]
fn semantic_errors_preserve_enabled_flags_and_named_siblings() -> Result<()> {
    let root = tempfile::tempdir()?;
    let paths = crate::paths::Paths::for_test(root.path());
    crate::test_support::write_global_config(
        &paths,
        "[machine.overload.warning]\nenabled = false\nmemory_used_percent = 0\n[resources.good]\ncapacity = 1\n[resources.bad]\ncapacity = 0\n[ports]\nstart = 0\n[ports.web]\nport = 8080\n",
    );
    let config = super::super::Config::load(&paths)?;
    assert!(!config.machine.overload.warning.enabled);
    assert!(config.repository.resources.contains_key("good"));
    assert!(!config.repository.resources.contains_key("bad"));
    let settings = config.resolve(&Default::default())?;
    assert!(settings.ports.definitions.contains_key("web"));
    assert_eq!(config.diagnostics.len(), 3, "{:?}", config.diagnostics);
    Ok(())
}

#[test]
fn an_invalid_combination_skips_the_written_value_and_preserves_its_siblings() -> Result<()> {
    let root = tempfile::tempdir()?;
    let paths = crate::paths::Paths::for_test(root.path());
    crate::test_support::write_global_config(
        &paths,
        "[machine.overload.warning]\nenabled = false\n[machine.overload.memory]\nused_percent = 50\n[ports]\nend = 4000\n[ports.web]\nport = 8080\n",
    );
    let config = super::super::Config::load(&paths)?;
    assert!(!config.machine.overload.warning.enabled);
    let settings = config.resolve(&Default::default())?;
    assert!(settings.ports.definitions.contains_key("web"));
    assert_eq!(settings.ports.end, 65535);
    assert!(
        config
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.setting
                == ["machine", "overload", "memory", "used_percent"]),
        "{:?}",
        config.diagnostics
    );
    Ok(())
}

#[test]
fn repository_reads_keep_global_modes_whose_rules_come_from_files() -> Result<()> {
    let root = tempfile::tempdir()?;
    let paths = crate::paths::Paths::for_test(root.path());
    crate::test_support::write_global_config(&paths, "[modes.triage]\nrules = ['testing']\n");
    crate::test_support::write_beside_global_config(
        &paths,
        "rules/testing.md",
        "Run focused tests.",
    );
    let config = super::super::Config::load(&paths)?;
    let layers = config.recover_layers(&Default::default())?;
    assert!(layers.diagnostics.is_empty(), "{:?}", layers.diagnostics);
    let settings = config.resolve(&layers)?;
    assert!(
        settings.diagnostics.is_empty(),
        "{:?}",
        settings.diagnostics
    );
    assert_eq!(
        settings.modes.get("triage").context("missing mode")?.rules,
        ["testing"]
    );
    Ok(())
}

#[test]
fn an_invalid_mode_combination_preserves_the_modes_other_settings() -> Result<()> {
    let root = tempfile::tempdir()?;
    let paths = crate::paths::Paths::for_test(root.path());
    crate::test_support::write_global_config(
        &paths,
        "[modes.triage]\nrepository = false\nworktree = true\ninstructions = 'Sort issues.'\n",
    );
    let config = super::super::Config::load_with_templates(&paths)?;
    let settings = config.resolve(&Default::default())?;
    let mode = settings.modes.get("triage").context("missing mode")?;
    assert_eq!(mode.worktree, crate::config::modes::ModeWorktree::None);
    assert!(!mode.repository);
    assert_eq!(mode.instructions, "Sort issues.");
    assert_eq!(config.diagnostics.len(), 1, "{:?}", config.diagnostics);
    assert_eq!(
        config.diagnostics[0].setting,
        ["modes", "triage", "worktree"]
    );
    Ok(())
}

#[test]
fn layered_section_errors_name_only_layers_that_set_the_section() -> Result<()> {
    let root = tempfile::tempdir()?;
    let paths = crate::paths::Paths::for_test(root.path());
    crate::test_support::write_global_config(
        &paths,
        "[machine.proxies.team]\nupstream = 'https://example.com/v1'\n",
    );
    let config = super::super::Config::load(&paths)?;
    let layers = super::super::repo::ConfigLayers {
        worktree_file: super::super::repo::parse("[agents.profiles.codex]\nproxy = 'team'\n")?,
        ..Default::default()
    };
    let settings = config.resolve(&layers)?;
    assert_eq!(settings.diagnostics.len(), 1, "{:?}", settings.diagnostics);
    assert_eq!(settings.diagnostics[0].file, PathBuf::from(".shoal.toml"));
    Ok(())
}

#[test]
fn an_mcp_server_without_a_command_recovers_in_global_and_repository_layers() -> Result<()> {
    let root = tempfile::tempdir()?;
    let paths = crate::paths::Paths::for_test(root.path());
    let text = "[mcp.\"bad name\"]\ncommand = 'server'\n[mcp.docs]\nargs = ['--stdio']\n[mcp.valid]\ncommand = 'server'\n[sleep]\nenabled = false\n";
    crate::test_support::write_global_config(&paths, text);
    let global = super::super::Config::load(&paths)?;
    let worktree = root.path().join("worktree");
    std::fs::create_dir(&worktree)?;
    let path = worktree.join(".shoal.toml");
    std::fs::write(&path, text)?;
    let (worktree_file, worktree_template_files, diagnostics, _) =
        super::super::repo::read(&worktree)?;
    let repository = super::super::repo::ConfigLayers {
        worktree_file,
        worktree_template_files,
        diagnostics,
        worktree_path: Some(path),
        ..Default::default()
    };
    let settings = [
        global.resolve(&Default::default())?,
        super::super::Config::default().resolve(&repository)?,
    ];
    for settings in settings {
        assert!(!settings.sleep.enabled);
        let servers: Vec<_> = settings.mcp.enabled().map(|(name, _)| name).collect();
        assert_eq!(servers, ["valid"]);
        assert_eq!(settings.diagnostics.len(), 2, "{:?}", settings.diagnostics);
        for name in ["bad name", "docs"] {
            assert!(
                settings
                    .diagnostics
                    .iter()
                    .any(|diagnostic| diagnostic.setting == ["mcp", name]),
                "{:?}",
                settings.diagnostics
            );
        }
    }
    assert!(super::super::Config::parse(text, &paths).is_err());
    Ok(())
}

#[test]
fn skipped_global_triggers_keep_their_signing_secrets_out_of_agent_settings() -> Result<()> {
    let secrets = "[secrets.HOOK]\nvalue = 'signing-key'\n[secrets.API_KEY]\nvalue = 'api-key'\n";
    let broken = format!("{secrets}[triggers.hook]\non = 'webhook'\nsecret = 'HOOK'\n");
    for file in ["config.toml", "shared/config.toml"] {
        let root = tempfile::tempdir()?;
        let paths = crate::paths::Paths::for_test(root.path());
        crate::test_support::write_beside_global_config(&paths, file, &broken);
        let config = super::super::Config::load(&paths)?;
        let settings = config.resolve(&Default::default())?;
        assert_eq!(
            settings
                .agent_secrets
                .keys()
                .map(String::as_str)
                .collect::<Vec<_>>(),
            ["API_KEY"],
            "{file}: {:?}",
            settings.diagnostics
        );
        crate::test_support::write_beside_global_config(&paths, file, secrets);
        let config = super::super::Config::load(&paths)?;
        let settings = config.resolve(&Default::default())?;
        assert!(settings.agent_secrets.contains_key("HOOK"), "{file}");
    }
    Ok(())
}

#[test]
fn malformed_global_trigger_discovery_withholds_fallback_secrets_until_repair() -> Result<()> {
    let root = tempfile::tempdir()?;
    let paths = crate::paths::Paths::for_test(root.path());
    crate::test_support::write_beside_global_config(
        &paths,
        "shared/config.toml",
        "[secrets.HOOK]\nvalue = 'signing-key'\n",
    );
    crate::test_support::write_global_config(&paths, "[triggers.hook\n");
    let config = super::super::Config::load(&paths)?;
    assert!(
        config
            .resolve(&Default::default())?
            .agent_secrets
            .is_empty()
    );
    crate::test_support::write_global_config(&paths, "");
    let config = super::super::Config::load(&paths)?;
    assert!(
        config
            .resolve(&Default::default())?
            .agent_secrets
            .contains_key("HOOK")
    );
    Ok(())
}

#[test]
fn invalid_profile_names_recover_before_entry_validation() -> Result<()> {
    let text = "[sleep]\nenabled = false\n[agents.profiles.\"bad.name\"]\nprompt_cache_minutes = 0\n[agents.profiles.good]\nbase = 'claude'\nprompt_cache_minutes = 10\n";
    let mut diagnostics = Vec::new();
    let mut sources = [Source::new(
        "config.toml".into(),
        text.into(),
        &mut diagnostics,
    )];
    let config = recover(&mut sources, &mut diagnostics, |sources| {
        sources[0].parse(super::super::repo::parse)
    })?;
    assert_eq!(config.sleep.enabled, Some(false));
    assert!(config.agents.profiles.contains_key("good"));
    assert!(!config.agents.profiles.contains_key("bad.name"));
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    assert_eq!(diagnostics[0].setting, ["agents", "profiles", "bad.name"]);
    assert!(super::super::repo::parse(text).is_err());
    Ok(())
}

#[test]
fn conflicting_machine_value_forms_fall_back_to_the_shared_value() -> Result<()> {
    use super::super::{Config, Shared};
    let root = tempfile::tempdir()?;
    let paths = crate::paths::Paths::for_test(root.path());
    let shared = "[machine.forges.\"forge.example\"]\nuser_token = { env = 'TOKEN' }\n";
    let own = "[sleep]\nenabled = false\n[machine.forges.\"forge.example\"]\nuser_token = { cmd = ['get-token'] }\n";
    let checked_shared = Shared::parse(shared, &paths)?;
    assert!(Config::parse_over(own, &checked_shared, &paths).is_err());
    crate::test_support::write_beside_global_config(&paths, "shared/config.toml", shared);
    crate::test_support::write_global_config(&paths, own);
    let original = std::fs::read_to_string(Config::path(&paths))?;
    let config = Config::load(&paths)?;
    assert!(!config.global_settings()?.sleep.enabled);
    let machine = serde_json::to_value(&config.machine)?;
    assert_eq!(
        machine["forges"]["forge.example"]["user_token"],
        serde_json::json!({"env": "TOKEN"})
    );
    assert_eq!(config.diagnostics.len(), 1, "{:?}", config.diagnostics);
    assert_eq!(
        config.diagnostics[0].setting,
        ["machine", "forges", "forge.example", "user_token"]
    );
    assert_eq!(std::fs::read_to_string(Config::path(&paths))?, original);
    Ok(())
}

#[test]
fn diagnostic_reasons_redact_wrong_shaped_and_cross_layer_credentials() -> Result<()> {
    use super::super::Config;
    let token = "private-token-for-layered-diagnostics";
    for (own, shared) in [
        (format!("[secrets]\nHOOK = '{token}'\n"), String::new()),
        (
            "[machine.forges.\"forge.example\"]\ntype = { same_as = 'user_token' }\n".into(),
            format!("[machine.forges.\"forge.example\"]\nuser_token = '{token}'\n"),
        ),
    ] {
        let root = tempfile::tempdir()?;
        let paths = crate::paths::Paths::for_test(root.path());
        crate::test_support::write_global_config(&paths, &own);
        crate::test_support::write_beside_global_config(&paths, "shared/config.toml", &shared);
        let config = Config::load(&paths)?;
        assert_eq!(config.diagnostics.len(), 1, "{:?}", config.diagnostics);
        let encoded = serde_json::to_string(&config.diagnostics)?;
        assert!(!encoded.contains(token), "{encoded}");
        assert!(encoded.contains("[redacted]"), "{encoded}");
    }
    Ok(())
}

#[test]
fn invalid_children_of_referenced_sections_skip_the_owning_reference() -> Result<()> {
    use super::super::Config;
    let root = tempfile::tempdir()?;
    let paths = crate::paths::Paths::for_test(root.path());
    let text = "[sleep]\nenabled = false\n[modes]\nz = { same_as = 'a' }\n[modes.a]\nlabel = 'dup'\ninstructions = 'Keep this mode.'\n";
    crate::test_support::write_global_config(&paths, text);
    let original = std::fs::read_to_string(Config::path(&paths))?;
    assert!(Config::parse(text, &paths).is_err());
    let config = Config::load(&paths)?;
    let settings = config.resolve(&Default::default())?;
    assert!(!settings.sleep.enabled);
    assert!(!settings.modes.contains_key("z"));
    assert_eq!(
        settings
            .modes
            .get("a")
            .context("missing retained mode")?
            .instructions,
        "Keep this mode."
    );
    assert_eq!(config.diagnostics.len(), 1, "{:?}", config.diagnostics);
    assert_eq!(config.diagnostics[0].setting, ["modes", "z"]);
    assert_eq!(std::fs::read_to_string(Config::path(&paths))?, original);
    Ok(())
}

#[test]
fn a_higher_layer_keeps_its_siblings_when_a_lower_reference_is_skipped() -> Result<()> {
    use super::super::{Config, repo};
    let root = tempfile::tempdir()?;
    let file = root.path().join(".shoal.toml");
    let text = "[modes]\nz = { same_as = 'a' }\n[modes.a]\nlabel = 'dup'\ninstructions = 'Keep this mode.'\n";
    std::fs::write(&file, text)?;
    let (worktree_file, worktree_template_files, diagnostics, _) = repo::read(root.path())?;
    let layers = repo::ConfigLayers {
        worktree_file,
        worktree_template_files,
        diagnostics,
        worktree_path: Some(file.clone()),
        local_config: repo::parse("[sleep]\nenabled = false\n[modes.local]\nworktree = false\n")?,
        local_path: Some(root.path().join("local.toml")),
        ..Default::default()
    };
    let settings = Config::default().resolve(&layers)?;
    assert!(!settings.sleep.enabled);
    let local = settings.modes.get("local").context("missing local mode")?;
    assert_eq!(local.worktree, crate::config::modes::ModeWorktree::None);
    assert!(!settings.modes.contains_key("z"));
    assert_eq!(
        settings
            .modes
            .get("a")
            .context("missing retained mode")?
            .instructions,
        "Keep this mode."
    );
    assert_eq!(settings.diagnostics.len(), 1, "{:?}", settings.diagnostics);
    assert_eq!(settings.diagnostics[0].file, file);
    assert_eq!(settings.diagnostics[0].setting, ["modes", "z"]);
    assert_eq!(std::fs::read_to_string(&file)?, text);
    Ok(())
}
