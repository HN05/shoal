use crate::config::{self, Config};

#[test]
fn commands_layer_by_name_and_replace_whole_argument_arrays() {
    let global =
        Config::from_toml("[commands]\nreview = ['global', '--flag']\ncheck = ['check']\n")
            .unwrap();
    let layers = config::repo::ConfigLayers {
        worktree_file: config::repo::parse("[commands]\nreview = ['file']\n").unwrap(),
        local_config: config::repo::parse("[commands]\nreview = ['saved', 'two words']\n").unwrap(),
        ..Default::default()
    };
    let effective = global.resolve(&layers).unwrap();
    assert_eq!(effective.commands["review"].argv, ["saved", "two words"]);
    assert_eq!(effective.commands["check"].argv, ["check"]);
}

#[test]
fn an_entry_table_says_its_command_never_pauses() {
    let global = Config::from_toml(
        "[commands]\ncheck = ['check']\ndeploy = { cmd = ['deploy'], pause = false }\nlint = { cmd = ['lint'] }\n",
    )
    .unwrap();
    let effective = global.resolve(&Default::default()).unwrap();
    let pauses = |name: &str| effective.commands[name].pauses;
    assert!(pauses("check") && pauses("lint"));
    assert!(!pauses("deploy"));
    assert_eq!(effective.commands["deploy"].argv, ["deploy"]);
}

#[test]
fn an_entry_that_never_pauses_writes_back_as_a_table() {
    let entry = super::CommandEntry {
        argv: vec!["deploy".into()],
        pauses: false,
        caches: vec!["dev".into()],
    };
    let written = toml::to_string(&std::collections::BTreeMap::from([(
        "deploy",
        entry.clone(),
    )]))
    .unwrap();
    assert!(written.contains("pause = false"), "{written}");
    let read: std::collections::BTreeMap<String, super::CommandEntry> =
        toml::from_str(&written).unwrap();
    assert_eq!(read["deploy"], entry);
}

#[test]
fn invalid_commands_are_rejected() {
    for config in [
        "[commands]\nreview = []",
        "[commands]\nreview = ['{args}']",
        "[commands]\nreview = ['tool', '{args}', '{args}']",
        "[commands]\nreview = ['']",
        "[commands]\nreview = ['   ']",
        "[commands]\nreview = ['tool', \"\\u0000\"]",
        "[commands]\n'bad name' = ['tool']",
        "[commands]\nreview = 'shell command'",
        "[commands]\nreview = { cmd = ['tool'], pauses = false }",
        "[commands]\nreview = { pause = false }",
    ] {
        assert!(config::repo::parse(config).is_err(), "{config}");
    }
}

#[test]
fn outside_a_workspace_only_the_directory_placeholder_has_a_value() {
    let argv = |args: &[&str]| args.iter().map(|arg| arg.to_string()).collect::<Vec<_>>();
    let placeholder = |args: &[&str]| super::workspace_only_placeholder(&argv(args));
    assert_eq!(placeholder(&["tool", "{path}", "{prompt}", "{args}"]), None);
    assert_eq!(
        placeholder(&["tool", "--name={workspace}"]),
        Some("{workspace}")
    );
    assert_eq!(placeholder(&["tool", "{branch}"]), Some("{branch}"));
    assert_eq!(
        placeholder(&["tool", "{diff_base}..HEAD"]),
        Some("{diff_base}")
    );
}

#[test]
fn built_in_names_are_valid_for_explicit_run() {
    for name in ["run", "list"] {
        let config = format!("[commands]\n{name} = ['tool']\n");
        assert!(config::repo::parse(&config).is_ok(), "{config}");
    }
}

#[test]
fn a_placeholder_left_out_drops_only_its_whole_arguments() {
    let commands = super::Commands::from([(
        "resume".to_owned(),
        vec!["run".into(), "{prompt}".into(), "--say={prompt}".into()],
    )]);
    let without = super::without_argument(&commands, "resume", "{prompt}");
    assert_eq!(without["resume"], ["run", "--say={prompt}"]);
}

#[test]
fn a_worktree_fills_the_placeholders_its_space_would_and_refuses_the_diff_base() {
    let worktree: crate::model::WorktreeRef = serde_json::from_value(serde_json::json!(
        {"id": "w", "number": 7, "path": "/work/fix-login", "branch": "fix"}
    ))
    .unwrap();
    let argv = ["code", "--name={workspace}", "{branch}", "{path}", "{args}"].map(String::from);

    let expanded = super::expand_in_worktree("edit", &argv, &worktree, vec!["-n".into()]);

    assert_eq!(
        expanded.unwrap(),
        ["code", "--name=fix-login", "fix", "/work/fix-login", "-n"]
    );
    let diff = ["tool", "{diff_base}..HEAD"].map(String::from);
    let refused = super::expand_in_worktree("review", &diff, &worktree, Vec::new());
    assert!(refused.is_err(), "{refused:?}");
}
