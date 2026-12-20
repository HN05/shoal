use std::{
    collections::{BTreeMap, BTreeSet},
    ffi::OsString,
    path::{Path, PathBuf},
    time::Duration,
};

use anyhow::Result;

use super::*;

fn parse(text: &str) -> Result<Tools> {
    let config = crate::config::Config::parse(text, &crate::paths::Paths::for_test("/home/test"))?;
    Ok(config.resolve(&Default::default())?.tools)
}

fn built_in() -> Tools {
    tools(&Default::default())
}

fn launch<'a>(tools: &'a Tools, name: &str) -> &'a LaunchProfile {
    &tools[name].launch
}

fn arguments<'a>(tools: &'a Tools, name: &str) -> &'a Arguments {
    &launch(tools, name).arguments
}

fn skill_dirs(tools: &Tools, home: &Path) -> Result<BTreeMap<String, Option<PathBuf>>> {
    tools
        .iter()
        .map(|(name, tool)| {
            let directory = tool.skill_dir(&BTreeMap::new(), home)?;
            Ok((name.clone(), directory.map(|directory| directory.path)))
        })
        .collect()
}

fn runs_as_agent(tools: &Tools, name: &str) -> bool {
    agents(tools).any(|agent| agent == name)
}

#[test]
fn codex_resume_keeps_the_configured_directory() {
    let agents =
        parse("[agents.profiles.codex]\nresume = ['resume', '--cd', 'src', '{session}']").unwrap();
    assert_eq!(
        arguments(&agents, "codex").resume_args(Some(&"s1".into())),
        Some(["resume", "--cd", "src", "s1"].map(OsString::from).to_vec())
    );
}

#[test]
fn configured_providers_add_launchers_and_skill_directories() {
    let agents = parse(
        "[agents.profiles.droid]\ncommand = ['droid', '{args}']\n[agents.profiles.claude]\nskill_dir = '~/claude-skills'\n[agents.profiles.notes]\nskill_dir = '/skills'\n",
    )
    .unwrap();
    assert!(runs_as_agent(&agents, "droid"));
    assert!(!runs_as_agent(&agents, "notes"));
    let directories = skill_dirs(&agents, Path::new("/home")).unwrap();
    assert_eq!(directories["claude"], Some("/home/claude-skills".into()));
    assert_eq!(directories["notes"], Some("/skills".into()));
    assert_eq!(directories["droid"], None);
}

#[test]
fn a_profile_takes_its_bases_skill_directory_unless_it_sets_one() {
    let agents = parse(
        "[agents.profiles.droid]\ncommand = ['droid']\nskill_dir = '/droid'\n\
         [agents.profiles.droid-fast]\nbase = 'droid'\n\
         [agents.profiles.droid-own]\nbase = 'droid'\nskill_dir = '~/own'\n",
    )
    .unwrap();
    let directories = skill_dirs(&agents, Path::new("/home")).unwrap();
    assert_eq!(directories["droid-fast"], Some("/droid".into()));
    assert_eq!(directories["droid-own"], Some("/home/own".into()));
    for text in [
        "[agents.profiles.notes]\nskill_dir = 'relative'\n",
        "[agents.profiles.notes]\nskill_dir = '~notes'\n",
    ] {
        assert!(parse(text).is_err(), "{text}");
    }
}

#[test]
fn instruction_arguments_preserve_empty_and_literal_text() {
    let agents = built_in();
    for name in ["claude", "codex"] {
        assert_eq!(
            arguments(&agents, name).instruction_args(""),
            Some(Vec::new())
        );
    }
    assert_eq!(arguments(&agents, "pi").instruction_args("text"), None);
    let text = "quotes: \" and newlines\n$(false)";
    assert_eq!(
        arguments(&agents, "claude").instruction_args(text),
        Some(vec![OsString::from("--append-system-prompt"), text.into()])
    );
    // Codex reads a literal TOML string.
    let text = "quotes: \"'''\\\nUnicode: 日本語 $(false)";
    let args = arguments(&agents, "codex").instruction_args(text).unwrap();
    let value: toml::Value = toml::from_str(args[1].to_str().unwrap()).unwrap();
    assert_eq!(value["developer_instructions"].as_str(), Some(text));
}

#[test]
fn configured_arguments_replace_built_in_ones_entry_by_entry() {
    let agents = parse(
        "[agents.profiles.claude]\nresume = ['--resume={session}']\n[agents.profiles.droid]\ncommand = ['droid']\ninstructions = ['--system', '{instructions}']\n",
    )
    .unwrap();
    let claude = arguments(&agents, "claude");
    assert_eq!(
        claude.resume_args(Some(&"s1".into())),
        Some(vec![OsString::from("--resume=s1")])
    );
    assert_eq!(claude.resume_args(None), Some(vec!["--continue".into()]));
    let droid = arguments(&agents, "droid");
    assert_eq!(
        droid.instruction_args("be brief"),
        Some(vec!["--system".into(), "be brief".into()])
    );
    assert_eq!(droid.resume_args(None), None);
    for config in [
        "[agents.profiles.droid]\ninstructions = ['--system']\n",
        "[agents.profiles.droid]\nresume = ['--resume']\n",
    ] {
        assert!(parse(config).is_err(), "{config}");
    }
}

#[test]
fn fork_arguments_name_the_forked_session() {
    let agents = parse(
        "[agents.profiles.droid]\ncommand = ['droid']\nfork = ['--fork', '{session}']\n[agents.profiles.claude-direct]\nbase = 'claude'\n",
    )
    .unwrap();
    assert_eq!(
        arguments(&agents, "claude-direct").fork_args(&"s1".into(), "/work/child"),
        Some(vec![
            OsString::from("--resume"),
            "s1".into(),
            "--fork-session".into()
        ])
    );
    assert_eq!(
        arguments(&agents, "codex").fork_args(&"s1".into(), "/work/child"),
        Some(vec![
            OsString::from("fork"),
            "s1".into(),
            "--cd".into(),
            "/work/child".into()
        ])
    );
    assert_eq!(
        arguments(&agents, "droid").fork_args(&"s1".into(), "/work/child"),
        Some(vec![OsString::from("--fork"), "s1".into()])
    );
    assert_eq!(
        arguments(&agents, "pi").fork_args(&"s1".into(), "/work/child"),
        None
    );
    let error = format!(
        "{:#}",
        parse("[agents.profiles.droid]\ncommand = ['droid']\nfork = ['--fork']\n").unwrap_err()
    );
    assert!(error.contains("agents.profiles.droid.fork"), "{error}");
}

#[test]
fn argument_templates_alone_make_no_agent_of_a_shortcut() {
    let agents =
        parse("[commands]\nhelper = ['helper']\n[agents.profiles.helper]\nresume_latest = ['--continue']\n")
            .unwrap();
    assert!(!runs_as_agent(&agents, "helper"));
    assert_eq!(
        arguments(&agents, "helper").resume_args(None),
        Some(vec![OsString::from("--continue")])
    );
}

#[test]
fn directory_arguments_name_one_directory_each() {
    let directory = Path::new("/shoal/repo");
    let agents = parse(
        "[agents.profiles.codex]\nadd_dir = []\n[agents.profiles.droid]\ncommand = ['droid']\nadd_dir = ['--dir', '{directory}']\n",
    )
    .unwrap();
    assert_eq!(
        arguments(&agents, "claude").add_dir_args(directory),
        [OsString::from("--add-dir=/shoal/repo")]
    );
    assert_eq!(
        arguments(&built_in(), "codex").add_dir_args(directory),
        [OsString::from("--add-dir"), "/shoal/repo".into()]
    );
    assert!(
        arguments(&agents, "codex")
            .add_dir_args(directory)
            .is_empty()
    );
    assert_eq!(
        arguments(&agents, "droid").add_dir_args(directory),
        [OsString::from("--dir"), "/shoal/repo".into()]
    );
    assert!(arguments(&agents, "pi").add_dir_args(directory).is_empty());
    let error = format!(
        "{:#}",
        parse("[agents.profiles.droid]\nadd_dir = ['--dir']\n").unwrap_err()
    );
    assert!(
        error.contains("agents.profiles.droid.add_dir") && error.contains("{directory}"),
        "{error}"
    );
}

#[test]
fn no_tool_takes_the_name_of_every_tools_instructions() {
    let refusal = parse("[agents.profiles.all]\nbase = 'claude'\n").unwrap_err();
    assert!(
        format!("{refusal:#}").contains("every AI tool"),
        "{refusal:#}"
    );
}

#[test]
fn provider_launchers_need_portable_names() {
    for config in [
        "[agents.profiles.Droid]\ncommand = ['droid']\n",
        "[agents.profiles.droid]\ncommand = []\n",
    ] {
        assert!(parse(config).is_err(), "{config}");
    }
    parse("[agents.profiles.codex]\ncommand = ['codex']\n").unwrap();
    parse(
        "[agents.profiles.list]\ncommand = ['list']\n[agents.profiles.status]\nbase = 'claude'\n",
    )
    .unwrap();
    parse("[commands]\ndroid = ['droid']\n[agents.profiles.droid]\ncommand = ['droid']\n").unwrap();
}

#[test]
fn retry_defaults_to_on_for_claude_and_its_profiles() {
    let agents = parse(
        "[agents.profiles.claude-direct]\nbase = 'claude'\n[agents.profiles.claude-fast]\nbase = 'claude-direct'\n[agents.profiles.droid]\ncommand = ['droid']\n",
    )
    .unwrap();
    assert!(agents["claude-fast"].retry);
    assert!(!agents["droid"].retry);
}

#[test]
fn retry_uses_the_nearest_explicit_setting() {
    let agents = parse(
        "[agents.profiles.claude]\nretry = false\n[agents.profiles.claude-direct]\nbase = 'claude'\n[agents.profiles.claude-auto]\nbase = 'claude-direct'\nretry = true\n[agents.profiles.claude-manual]\nbase = 'claude-auto'\nretry = false\n[agents.profiles.droid]\ncommand = ['droid']\nretry = true\n[agents.profiles.droid-profile]\nbase = 'droid'\n",
    )
    .unwrap();
    assert!(!agents["claude"].retry);
    assert!(!agents["claude-direct"].retry);
    assert!(agents["claude-auto"].retry);
    assert!(!agents["claude-manual"].retry);
    assert!(agents["droid"].retry);
    assert!(agents["droid-profile"].retry);
    assert!(parse("[agents.profiles.notes]\nretry = true\n").is_err());
}

#[test]
fn transport_acp_picks_the_acp_integration_whatever_the_base() {
    let tools = parse(
        "[agents.profiles.claude-acp]\nbase = 'claude'\ncommand = ['claude-agent-acp']\ntransport = 'acp'\n[agents.profiles.claude-direct]\nbase = 'claude-acp'\ntransport = 'terminal'\n[agents.profiles.droid]\ncommand = ['droid', 'acp']\ntransport = 'acp'\n",
    )
    .unwrap();
    assert_eq!(tools["claude-acp"].integration, IntegrationKind::Acp);
    assert_eq!(tools["droid"].integration, IntegrationKind::Acp);
    // The nearest transport decides; a terminal one keeps the base's own.
    assert_eq!(tools["claude-direct"].integration, IntegrationKind::Claude);
    assert!(parse("[agents.profiles.droid]\ncommand = ['droid']\ntransport = 'pipe'\n").is_err());
}

#[test]
fn a_terminal_transport_launches_a_built_in_acp_tool_plainly() {
    assert_eq!(built_in()["opencode"].integration, IntegrationKind::Acp);
    let tools =
        parse("[agents.profiles.opencode]\ncommand = ['opencode']\ntransport = 'terminal'\n")
            .unwrap();
    assert_eq!(tools["opencode"].integration, IntegrationKind::None);
}

#[test]
fn launch_profiles_inherit_along_their_bases() {
    let agents = parse(
        "[agents.profiles.claude-direct]\nbase = 'claude'\nresume = ['--resume={session}']\nenv = { CLAUDE_CONFIG_DIR = '~/.claude-direct', MODE = 'direct' }\nenv_remove = ['ANTHROPIC_BASE_URL', 'MODE_OLD']\n[agents.profiles.claude-fast]\nbase = 'claude-direct'\nenv = { MODE_OLD = 'kept' }\nenv_remove = ['MODE']\n",
    )
    .unwrap();
    assert!(runs_as_agent(&agents, "claude-fast"));
    assert_eq!(agents["claude-fast"].integration, IntegrationKind::Claude);
    let fast = arguments(&agents, "claude-fast");
    assert_eq!(
        fast.resume_args(Some(&"s1".into())),
        Some(vec!["--resume=s1".into()])
    );
    assert_eq!(fast.resume_args(None), Some(vec!["--continue".into()]));
    assert_eq!(fast.instructions, arguments(&agents, "claude").instructions);
    let fast = &launch(&agents, "claude-fast").environment;
    assert_eq!(
        fast.values(Path::new("/home")),
        BTreeMap::from([
            (
                "CLAUDE_CONFIG_DIR".to_owned(),
                OsString::from("/home/.claude-direct")
            ),
            ("MODE_OLD".to_owned(), "kept".into()),
        ])
    );
    assert_eq!(
        fast.remove,
        BTreeSet::from(["ANTHROPIC_BASE_URL".to_owned(), "MODE".to_owned()])
    );
    assert_eq!(
        launch(&agents, "claude").environment,
        Environment::default()
    );
    let directories = skill_dirs(&agents, Path::new("/home")).unwrap();
    assert_eq!(
        directories["claude-fast"],
        Some("/home/.claude-direct/skills".into())
    );
}

#[test]
fn launch_profiles_follow_the_launcher_in_effect() {
    let settings = crate::config::Config::from_toml(
        "[agents.profiles.droid]\ncommand = ['droid']\n[agents.profiles.droid-direct]\nbase = 'droid'\n[agents.profiles.claude-direct]\nbase = 'claude'\n[agents.profiles.claude-own]\nbase = 'claude'\ncommand = ['claude-own']\n[agents.profiles.claude]\ncommand = ['repo-claude']\n",
    ).unwrap().resolve(&Default::default()).unwrap();
    let commands = settings.launchers;
    assert_eq!(commands["claude-direct"], ["repo-claude"]);
    assert_eq!(commands["droid-direct"], ["droid"]);
    assert_eq!(commands["claude-own"], ["claude-own"]);
}

#[test]
fn launch_profiles_need_a_reachable_base_and_valid_variables() {
    for config in [
        "[agents.profiles.direct]\nbase = 'missing'\n",
        "[agents.profiles.direct]\nbase = 'notes'\n[agents.profiles.notes]\nskill_dir = '/s'\n",
        "[agents.profiles.one]\nbase = 'two'\n[agents.profiles.two]\nbase = 'one'\n",
        "[agents.profiles.self]\nbase = 'self'\n",
        "[agents.profiles.direct]\nbase = 'claude'\nenv = { 'bad-name' = 'x' }\n",
        "[agents.profiles.direct]\nbase = 'claude'\nenv_remove = ['CLAUDE_CONFIG_DIR']\n",
        "[agents.profiles.direct]\nbase = 'claude'\nenv = { CODEX_HOME = 'relative' }\n",
        "[agents.profiles.notes]\nenv = { MODE = 'x' }\n",
    ] {
        assert!(parse(config).is_err(), "{config}");
    }
    parse("[agents.profiles.claude]\nenv_remove = ['ANTHROPIC_BASE_URL']\n").unwrap();
}

#[test]
fn prompt_cache_lifetime_prefers_configured_then_reported_then_the_tools_default() {
    let agents = parse(
        "[agents.profiles.claude-short]\nbase = 'claude'\nprompt_cache_minutes = 5\n[agents.profiles.claude-shorter]\nbase = 'claude-short'\n[agents.profiles.codex-long]\nbase = 'codex'\nprompt_cache_minutes = 720\n[agents.profiles.codex-fast]\nbase = 'codex'\n",
    )
    .unwrap();
    let minutes = |minutes: u64| Duration::from_secs(minutes * 60);
    assert_eq!(
        agents["claude"].prompt_cache(Some(minutes(60))),
        minutes(60)
    );
    assert_eq!(
        agents["claude-shorter"].prompt_cache(Some(minutes(60))),
        minutes(5)
    );
    assert_eq!(agents["codex-long"].prompt_cache(None), minutes(720));
    assert_eq!(
        agents["codex-fast"].prompt_cache(None),
        agents["codex"].prompt_cache(None)
    );
    assert_eq!(
        agents["codex-fast"].prompt_cache(Some(minutes(7))),
        minutes(7)
    );
    for tool in ["claude", "codex", "pi", "opencode", "grok"] {
        assert!(agents[tool].prompt_cache(None) > Duration::ZERO, "{tool}");
    }
    for config in [
        "[agents.profiles.notes]\nprompt_cache_minutes = 5\n",
        "[agents.profiles.codex]\nprompt_cache_minutes = 0\n",
    ] {
        assert!(parse(config).is_err(), "{config}");
    }
}

#[test]
fn model_arguments_select_the_model_and_effort_or_name_the_missing_template() {
    let agents = parse(
        "[agents.profiles.droid]\ncommand = ['droid']\nmodel_args = ['--model={model}']\n[agents.profiles.claude-fast]\nbase = 'claude'\neffort_args = ['--effort', '{effort}', '--fast']\n",
    )
    .unwrap();
    let choice = |model: Option<&str>, effort: Option<&str>| crate::agent::ModelChoice {
        model: model.map(str::to_owned),
        effort: effort.map(str::to_owned),
    };
    let both = choice(Some("m1"), Some("high"));
    assert_eq!(
        arguments(&agents, "claude").model_args(&both),
        Ok(["--model", "m1", "--effort", "high"]
            .map(OsString::from)
            .to_vec())
    );
    assert_eq!(
        arguments(&agents, "claude-fast").model_args(&both),
        Ok(["--model", "m1", "--effort", "high", "--fast"]
            .map(OsString::from)
            .to_vec())
    );
    let droid = arguments(&agents, "droid");
    assert_eq!(
        droid.model_args(&choice(Some("m1"), None)),
        Ok(vec![OsString::from("--model=m1")])
    );
    assert_eq!(droid.model_args(&both), Err("effort_args"));
    assert_eq!(
        arguments(&agents, "pi").model_args(&both),
        Err("model_args")
    );
    assert_eq!(
        arguments(&agents, "pi").model_args(&Default::default()),
        Ok(Vec::new())
    );
    // Claude's effort variable overrides its flag, so a launch sets both.
    let claude = launch(&agents, "claude-fast");
    assert_eq!(
        claude.environment_with(&both).values(Path::new("/home")),
        BTreeMap::from([("CLAUDE_CODE_EFFORT_LEVEL".to_owned(), "high".into())])
    );
    assert_eq!(
        launch(&agents, "codex").environment_with(&both),
        Environment::default()
    );
    assert_eq!(
        claude.effort_environment(&both),
        Some(("CLAUDE_CODE_EFFORT_LEVEL", "high".to_owned()))
    );
    assert_eq!(launch(&agents, "codex").effort_environment(&both), None);
}

#[test]
fn configured_models_follow_the_nearest_entry_per_option() {
    let agents = parse(
        "[agents.profiles.claude]\nmodel = 'opus'\neffort = 'high'\n[agents.profiles.claude-fast]\nbase = 'claude'\nmodel = 'haiku'\n",
    )
    .unwrap();
    let model = &agents["claude-fast"].model;
    assert_eq!(model.model.as_deref(), Some("haiku"));
    assert_eq!(model.effort.as_deref(), Some("high"));
    assert!(agents["codex"].model.is_empty());
    for config in [
        "[agents.profiles.notes]\nmodel = 'x'\n",
        "[agents.profiles.codex]\neffort = ''\n",
        "[agents.profiles.droid]\ncommand = ['droid']\nmodel_args = ['--model']\n",
        "[agents.profiles.droid]\ncommand = ['droid']\neffort_args = ['-e']\n",
    ] {
        assert!(parse(config).is_err(), "{config}");
    }
}

#[test]
fn a_one_shot_run_takes_its_template_after_the_launcher_before_its_args() {
    let launcher = [
        "codex",
        "-m",
        "gpt",
        "{args}",
        "--sandbox",
        "danger-full-access",
    ]
    .map(String::from);
    let command = oneshot_command(&launcher, vec!["exec".into()]);
    assert_eq!(command, ["codex", "-m", "gpt", "exec"].map(OsString::from));
    let command = oneshot_command(
        &["claude".into(), "--model".into(), "opus".into()],
        vec!["-p".into()],
    );
    assert_eq!(
        command,
        ["claude", "--model", "opus", "-p"].map(OsString::from)
    );
}

#[test]
fn gate_templates_need_a_prompt_and_a_schema() {
    assert!(parse("[agents.profiles.claude]\ngate = ['{schema}']\n").is_err());
    assert!(parse("[agents.profiles.claude]\ngate = ['{prompt}']\n").is_err());
    assert!(parse("[agents.profiles.claude]\ngate = ['{prompt}', '{schema}']\n").is_ok());
}

#[test]
fn gate_runs_reach_shoal_and_stay_read_only() {
    let agents = parse("[agents.profiles.droid]\ncommand = ['droid']\n").unwrap();
    let schema = crate::ai::Schema {
        file: Path::new("/tmp/schema.json"),
        json: "{}",
    };
    let fields = ReviewFields {
        prompt: "Decide it",
        schema: Some(schema),
        output: Path::new("/tmp/verdict.json"),
    };
    let session = shoal_ids::agent_session_ids::AgentSessionId::from("0199a2".to_owned());
    let (codex, claude) = (arguments(&agents, "codex"), arguments(&agents, "claude"));
    let codex_runs = [
        codex.gate_args(&fields).unwrap(),
        codex.gate_resume_args(&fields, &session).unwrap(),
    ];
    for args in &codex_runs {
        assert!(
            args.contains(&"permissions.shoal_gate.filesystem={\":root\"=\"read\"}".into()),
            "{args:?}"
        );
    }
    let resumed = &codex_runs[1];
    assert_eq!(resumed[..2], ["exec", "resume"].map(OsString::from));
    assert_eq!(
        resumed[resumed.len() - 2..],
        ["0199a2", "Decide it"].map(OsString::from)
    );
    let claude_runs = [
        claude.gate_args(&fields).unwrap(),
        claude.gate_resume_args(&fields, &session).unwrap(),
    ];
    for args in &claude_runs {
        assert!(
            args.contains(&"--permission-mode=dontAsk".into()),
            "{args:?}"
        );
        let allowed = args
            .iter()
            .find_map(|arg| arg.to_str()?.strip_prefix("--allowedTools="))
            .unwrap();
        assert!(allowed.split(',').any(|tool| tool == "Bash(shoal:*)"));
        let settings = args
            .iter()
            .find_map(|arg| arg.to_str()?.strip_prefix("--settings="))
            .unwrap();
        let settings: serde_json::Value = serde_json::from_str(settings).unwrap();
        assert_eq!(settings["sandbox"]["allowUnsandboxedCommands"], false);
        assert_eq!(settings["sandbox"]["network"]["allowAllUnixSockets"], true);
    }
    let resumed = &claude_runs[1];
    let resume = resumed.iter().position(|arg| arg == "--resume").unwrap();
    assert_eq!(resumed[resume + 1], "0199a2");
    assert!(codex.gate_resume_writes_output());
    assert!(!claude.gate_resume_writes_output());
    let droid = arguments(&agents, "droid");
    assert_eq!(droid.gate_args(&fields), None);
    assert_eq!(droid.gate_resume_args(&fields, &session), None);
    let unnamed = "[agents.profiles.droid]\ncommand = ['droid']\ngate_resume = ['-p', '{prompt}', '{schema}']\n";
    assert!(parse(unnamed).is_err());
}

#[test]
fn efforts_are_the_named_tools_else_every_tools() {
    let claude = efforts(Some("claude"));
    assert!(
        claude.contains(&"max") && !claude.contains(&"minimal"),
        "{claude:?}"
    );
    let codex = efforts(Some("codex"));
    assert!(
        codex.contains(&"minimal") && !codex.contains(&"max"),
        "{codex:?}"
    );
    let every = efforts(Some("claude-fast"));
    assert_eq!(every, efforts(None));
    for effort in claude.iter().chain(&codex) {
        assert_eq!(
            every.iter().filter(|known| *known == effort).count(),
            1,
            "{every:?}"
        );
    }
}
