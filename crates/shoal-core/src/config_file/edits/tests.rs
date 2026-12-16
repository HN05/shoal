use super::*;

#[test]
fn edits_dotted_and_quoted_keys_without_losing_comments() {
    let source = "# policy\n[cleanup.auto]\nenabled = true # keep\nidle_minutes = 30\n";
    let result = edit(source, "cleanup.auto.enabled", Some("false")).unwrap();
    assert_eq!(result, source.replace("true", "false"));
    let result = edit(&result, "commands.\"test.unit\"", Some("['cargo', 'test']")).unwrap();
    let parsed: toml::Value = toml::from_str(&result).unwrap();
    assert_eq!(parsed["commands"]["test.unit"][0].as_str(), Some("cargo"));
    let result = edit(&result, "commands.\"test.unit\"", None).unwrap();
    assert!(!result.contains("test.unit"), "{result}");
    assert!(result.contains("# keep"), "{result}");
}

#[test]
fn settings_added_to_the_template_go_above_its_comments_in_order() {
    let template = include_str!("../../../configs/default.toml");
    let result = edit(template, "cleanup.auto.idle_minutes", Some("20")).unwrap();
    let result = edit(&result, "agents.default", Some("claude")).unwrap();
    let (settings, comments) = result.split_at(result.find("# ").unwrap());
    assert_eq!(
        settings,
        "[cleanup.auto]\nidle_minutes = 20\n\n[agents]\ndefault = \"claude\"\n"
    );
    assert_eq!(comments, template);
}

#[test]
fn handles_inline_tables_and_refuses_to_traverse_scalars() {
    let result = edit("codex = { model = 'fast' }\n", "codex.model", Some("slow")).unwrap();
    let parsed: toml::Value = toml::from_str(&result).unwrap();
    assert_eq!(parsed["codex"]["model"].as_str(), Some("slow"));
    assert!(
        edit(
            "agents.default = 'codex'",
            "agents.default.mode",
            Some("app")
        )
        .is_err()
    );
    assert!(edit("", "missing", None).is_err());
    assert!(edit("", "x..y", Some("1")).is_err());
}

#[test]
fn applies_changes_in_order_and_names_the_failing_key() {
    let change = |key: &str, value: Option<&str>| Change {
        key: key.into(),
        value: value.map(Into::into),
    };
    let result = apply(
        "",
        &[
            change("a.b", Some("1")),
            change("c", Some("x")),
            change("a.b", None),
        ],
    )
    .unwrap();
    let parsed: toml::Value = toml::from_str(&result).unwrap();
    assert_eq!(parsed["c"].as_str(), Some("x"));
    assert!(parsed["a"].get("b").is_none());
    let error = apply("", &[change("c", Some("x")), change("missing", None)]).unwrap_err();
    assert!(format!("{error:#}").contains("edit missing"), "{error:#}");
}

#[test]
fn a_scoped_config_edit_sets_only_permissions_its_space_holds() {
    use crate::config::{Config, permissions};

    let settings = Config::from_toml("")
        .unwrap()
        .resolve(&Default::default())
        .unwrap();
    let worker = permissions::resolve(&settings, None).unwrap();
    let set = |key: &str, value: &str| Change {
        key: key.into(),
        value: Some(value.into()),
    };
    let held = |changes: &[Change]| ensure_permissions_held(changes, &worker);
    assert!(held(&[set("permissions.merge", "propose")]).is_ok());
    assert!(held(&[set("modes.orchestrate.permissions.daemon", "\"deny\"")]).is_ok());
    assert!(held(&[set("cleanup.auto.enabled", "false")]).is_ok());
    assert!(held(&[set("permissions.merge", "direct")]).is_err());
    assert!(held(&[set("\"permissions\" . merge", "'direct'")]).is_err());
    assert!(held(&[set("modes.orchestrate.permissions.admin", "direct")]).is_err());
    assert!(held(&[set("modes.orchestrate.permissions", "{}")]).is_err());
    assert!(held(&[set("triggers.nightly.mode", "orchestrate")]).is_err());
    assert!(held(&[set("triggers.nightly.task", "Check")]).is_err());
    let settings = Config::from_toml("[permissions]\ntriggers = 'direct'")
        .unwrap()
        .resolve(&Default::default())
        .unwrap();
    let trusted = permissions::resolve(&settings, None).unwrap();
    let trusted = |changes: &[Change]| ensure_permissions_held(changes, &trusted);
    assert!(trusted(&[set("triggers.nightly.mode", "orchestrate")]).is_ok());
    assert!(trusted(&[set("triggers.nightly.permission.merge", "propose")]).is_ok());
    assert!(trusted(&[set("triggers.nightly.permission.merge", "direct")]).is_err());
    assert!(trusted(&[set("triggers.nightly", "{ on = 'timer' }")]).is_err());
    let unset = Change {
        key: "permissions.push".into(),
        value: None,
    };
    assert!(held(&[unset]).is_err());
}

#[test]
fn old_agent_edits_name_the_new_paths_even_when_unset() {
    for (key, replacement) in [
        ("agent.default", "[agents]"),
        ("agents.claude", "[agents.profiles.claude]"),
        ("agents.copy.same_as", "[agents.profiles.copy]"),
        ("agents.'my-tool'.model", "[agents.profiles.my-tool]"),
    ] {
        for value in [Some("codex"), None] {
            let error = edit("", key, value).unwrap_err().to_string();
            assert!(error.contains(replacement), "{error}");
        }
    }
}

#[test]
fn label_edits_preserve_other_settings_and_match_whole_strings() {
    let target = EditTarget::Profile("my.agent".into());
    let change = labels::Change {
        add: Labels::from(["gpu=amd".into()]),
        remove: Labels::from(["gpu".into()]),
    };
    let text = r#"[agents.profiles."my.agent"]
model = "keep"
labels = ["gpu", "gpu=nvidia"]
"#;
    let edited = edit_labels(text, &target, &change).unwrap();
    let document: toml::Table = toml::from_str(&edited).unwrap();
    let profile = &document["agents"]["profiles"]["my.agent"];
    assert_eq!(profile["model"].as_str(), Some("keep"));
    assert_eq!(
        profile["labels"].clone().try_into::<Labels>().unwrap(),
        Labels::from(["gpu=amd".into(), "gpu=nvidia".into()])
    );
}

#[test]
fn labeling_empty_resource_overrides_preserves_their_policy_and_pool_members() -> Result<()> {
    use crate::config::repo::parse;

    let base = parse(
        r#"
        resources.gpu.capacity = 3
        resource_pools.lab.resources.phone.requires_approval = true
        resource_pools.lab.resources.tablet.capacity = 4
    "#,
    )?;
    let mut text = "[resources.gpu]\n[resource_pools.lab.resources.phone]".to_owned();
    let policies = |text: &str| {
        let merged = parse(text)?.over(base.clone());
        crate::resources::definitions(&merged.resources, &merged.resource_pools)
    };
    let before = policies(&text)?;
    for name in ["gpu", "lab.phone"] {
        let target = EditTarget::Resource(name.into());
        let mut change = labels::Change {
            add: Labels::from(["fast".into()]),
            ..Default::default()
        };
        text = edit_labels(&text, &target, &change)?;
        assert_eq!(policies(&text)?, before);
        std::mem::swap(&mut change.add, &mut change.remove);
        text = edit_labels(&text, &target, &change)?;
        assert_eq!(policies(&text)?, before);
    }
    Ok(())
}
