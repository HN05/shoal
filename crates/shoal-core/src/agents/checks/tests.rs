use super::*;

#[test]
fn launches_name_the_missing_program_or_undefined_agent() {
    let settings = crate::config::Config::from_toml(
        "[agents.profiles.probe]\ncommand = [\"shoal-test-missing-program\"]\n",
    )
    .unwrap()
    .resolve(&crate::config::repo::ConfigLayers::default())
    .unwrap();
    let error = ensure_installed(&"probe".into(), &settings, None).unwrap_err();
    assert!(
        error.to_string().contains("shoal-test-missing-program"),
        "{error}"
    );
    assert!(ensure_installed(&"undefined".into(), &settings, None).is_err());
}

#[test]
fn an_app_run_agent_takes_the_model_of_the_agent_it_starts() {
    let config = crate::config::Config::from_toml(
        "[agents]\ndefault = 'happy-claude'\neffort = 'xhigh'\n[agents.profiles.claude]\nmodel = 'opus'\neffort = 'low'\n",
    )
    .unwrap();
    let settings = config.resolve(&Default::default()).unwrap();
    let choice = |model: Option<&str>, effort: &str| ModelChoice {
        model: model.map(str::to_owned),
        effort: Some(effort.to_owned()),
    };
    assert_eq!(
        resolve_model(&settings, &"happy-claude".into(), Default::default()),
        choice(Some("opus"), "low")
    );
    assert_eq!(
        resolve_model(&settings, &"happy-codex".into(), Default::default()),
        ModelChoice::default()
    );
    let requested = ModelChoice {
        model: None,
        effort: Some("high".into()),
    };
    assert_eq!(
        resolve_model(&settings, &"happy-claude".into(), requested),
        choice(Some("opus"), "high")
    );
}

#[test]
fn changing_the_default_agent_preserves_each_profiles_model_and_effort() {
    for default in ["codex", "claude", "claude-work"] {
        let config = crate::config::Config::from_toml(&format!(
            "[agents]\ndefault = '{default}'\neffort = 'high'\nretry = true\n\
             [agents.profiles.codex]\nmodel = 'gpt-5.5'\n\
             [agents.profiles.claude]\nmodel = 'opus'\neffort = 'xhigh'\n\
             [agents.profiles.claude-work]\nbase = 'claude'"
        ))
        .unwrap();
        let settings = config.resolve(&Default::default()).unwrap();
        for (name, model, effort) in [
            ("codex", "gpt-5.5", "high"),
            ("claude", "opus", "xhigh"),
            ("claude-work", "opus", "xhigh"),
        ] {
            let actual = resolve_model(&settings, &name.into(), ModelChoice::default());
            assert_eq!(
                actual.model.as_deref(),
                Some(model),
                "{name}, default {default}"
            );
            assert_eq!(
                actual.effort.as_deref(),
                Some(effort),
                "{name}, default {default}"
            );
            assert!(settings.tools[name].retry, "{name}");
        }
    }
}

#[test]
fn missing_templates_skip_only_shared_values() {
    let settings = crate::config::Config::from_toml(
        "[agents]\nmodel = 'shared'\neffort = 'custom'\n\
         [agents.profiles.model]\ncommand = ['one']\nmodel_args = ['{model}']\n\
         [agents.profiles.effort]\ncommand = ['two']\neffort_args = ['{effort}']\n\
         [agents.profiles.strict]\nbase = 'model'\neffort = 'explicit'\n\
         [agents.profiles.child]\nbase = 'strict'",
    )
    .unwrap()
    .resolve(&Default::default())
    .unwrap();
    for (name, model, effort) in [
        ("model", Some("shared"), None),
        ("effort", None, Some("custom")),
        ("pi", None, None),
    ] {
        let agent = name.into();
        let choice = resolve_model(&settings, &agent, Default::default());
        assert_eq!(choice.model.as_deref(), model, "{name}");
        assert_eq!(choice.effort.as_deref(), effort, "{name}");
        check_model(&settings, &agent, &choice).unwrap();
    }
    for name in ["strict", "child"] {
        let agent = name.into();
        let choice = resolve_model(&settings, &agent, Default::default());
        let error = check_model(&settings, &agent, &choice)
            .unwrap_err()
            .to_string();
        assert!(error.contains("effort_args"), "{error}");
    }
}

#[test]
fn an_acp_agent_leaves_its_fork_and_model_to_what_it_advertises() {
    let settings = crate::config::Config::from_toml("")
        .unwrap()
        .resolve(&Default::default())
        .unwrap();
    let opencode = "opencode".into();
    ensure_forks(&settings, &opencode).unwrap();
    let choice = ModelChoice {
        model: Some("big".into()),
        effort: Some("high".into()),
    };
    check_model(&settings, &opencode, &choice).unwrap();
}
