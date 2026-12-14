use std::collections::BTreeMap;

use super::*;
use crate::test_support::printed;

fn proxy(upstream: &str, key: Option<&str>) -> shoal_core::proxy::Proxy {
    let key = key.map_or(String::new(), |env| format!("key = {{ env = '{env}' }}\n"));
    toml::from_str(&format!("upstream = '{upstream}'\n{key}")).unwrap()
}

/// A Claude agent's command.
fn claude() -> Vec<OsString> {
    vec!["claude".into()]
}

/// A Claude launch with no proxy running yet.
fn launch(home: &std::path::Path) -> AgentLaunch {
    AgentLaunch {
        git: crate::execution::agent_git::Launch::prepare(None, &Default::default()).unwrap(),
        push_gate: Default::default(),
        secrets: Default::default(),
        output: None,
        python: None,
        integration: Some(crate::ai::IntegrationKind::Claude),
        environment: Default::default(),
        home: home.to_owned(),
        routed: None,
        fetched_key: None,
        daemon: None,
        proxy: None,
        reads_terminal: false,
        inherited: Default::default(),
    }
}

#[tokio::test]
async fn a_restored_agent_runs_through_the_proxy_its_restore_command_names() {
    let home = tempfile::tempdir().unwrap();
    let mut launch = launch(home.path());
    let environment = BTreeMap::from([("PROXY_KEY".to_owned(), "sk-test".into())]);
    // A proxy enabled since the launch starts with the restore.
    let first = proxy("http://127.0.0.1:9", None);
    assert!(
        launch
            .restart_proxy(Some(first.clone()), &claude(), Path::new("/"), &environment)
            .await
            .unwrap()
    );
    let url = launch.proxy.as_ref().unwrap().url.clone();
    // The same proxy keeps running.
    assert!(
        !launch
            .restart_proxy(Some(first), &claude(), Path::new("/"), &environment)
            .await
            .unwrap()
    );
    assert_eq!(launch.proxy.as_ref().unwrap().url, url);
    // Another upstream or key replaces it, reading the key as a launch does.
    let moved = proxy("http://127.0.0.1:10", Some("PROXY_KEY"));
    assert!(
        launch
            .restart_proxy(Some(moved.clone()), &claude(), Path::new("/"), &environment)
            .await
            .unwrap()
    );
    assert_eq!(launch.routed, Some(moved));
    assert!(launch.proxy.is_some());
    let missing = proxy("http://127.0.0.1:10", Some("MISSING_PROXY_KEY"));
    let error = launch
        .restart_proxy(Some(missing), &claude(), Path::new("/"), &environment)
        .await
        .unwrap_err();
    assert!(
        format!("{error:#}").contains("MISSING_PROXY_KEY"),
        "{error:#}"
    );
    // Removing it stops it, which changes it too.
    assert!(
        launch
            .restart_proxy(None, &claude(), Path::new("/"), &environment)
            .await
            .unwrap()
    );
    assert!(launch.proxy.is_none());
    assert!(
        !launch
            .restart_proxy(None, &claude(), Path::new("/"), &environment)
            .await
            .unwrap()
    );
}

#[tokio::test]
async fn a_restore_whose_requests_go_elsewhere_replaces_a_proxy_without_an_upstream() {
    let home = tempfile::tempdir().unwrap();
    let mut launch = launch(home.path());
    let environment = BTreeMap::new();
    let retrying: shoal_core::proxy::Proxy = toml::from_str("").unwrap();
    let sent_to = |url: &str| -> Vec<OsString> {
        let settings = format!(r#"{{"env":{{"ANTHROPIC_BASE_URL":"{url}"}}}}"#);
        vec!["claude".into(), "--settings".into(), settings.into()]
    };
    let mut restart = async |command: Vec<OsString>| {
        let directory = home.path();
        let proxy = Some(retrying.clone());
        launch
            .restart_proxy(proxy, &command, directory, &environment)
            .await
            .unwrap()
    };
    assert!(restart(sent_to("http://127.0.0.1:9")).await);
    assert!(!restart(sent_to("http://127.0.0.1:9")).await);
    assert!(restart(sent_to("http://127.0.0.1:10")).await);
    let running = launch.proxy.as_ref().unwrap();
    assert_eq!(running.upstream, "http://127.0.0.1:10");
}

#[tokio::test]
async fn a_proxy_uses_the_key_its_command_printed_before_the_launch_registered() {
    let home = tempfile::tempdir().unwrap();
    let mut launch = launch(home.path());
    let fetched: shoal_core::proxy::Proxy =
        toml::from_str("upstream = 'http://127.0.0.1:9'\nkey = { cmd = ['echo', 'sk-cmd'] }")
            .unwrap();
    launch.fetched_key = fetch_command_key(Some(&fetched), None).await.unwrap();
    let key = fetched.key.clone().unwrap();
    assert_eq!(launch.fetched_key, Some((key.clone(), "sk-cmd".to_owned())));
    // The same command is not run again, so one that would fail never does.
    let failing: shoal_core::proxy::Proxy =
        toml::from_str("upstream = 'http://127.0.0.1:9'\nkey = { cmd = ['false'] }").unwrap();
    launch.fetched_key = Some((failing.key.clone().unwrap(), "sk-fetched".to_owned()));
    assert!(
        launch
            .restart_proxy(Some(failing), &claude(), Path::new("/"), &BTreeMap::new())
            .await
            .unwrap()
    );
    assert!(launch.proxy.is_some());
    // A key from the environment is read when the proxy starts.
    assert_eq!(
        fetch_command_key(Some(&proxy("http://host", Some("KEY"))), None)
            .await
            .unwrap(),
        None
    );
}

#[tokio::test(start_paused = true)]
async fn a_restore_that_runs_a_key_command_stops_it_at_the_limit() {
    let home = tempfile::tempdir().unwrap();
    let mut launch = launch(home.path());
    let hanging: shoal_core::proxy::Proxy =
        toml::from_str("upstream = 'http://127.0.0.1:9'\nkey = { cmd = ['sleep', '86400'] }")
            .unwrap();
    let error = launch
        .restart_proxy(Some(hanging), &claude(), Path::new("/"), &BTreeMap::new())
        .await
        .unwrap_err();
    assert!(
        format!("{error:#}").contains("did not finish within 60s"),
        "{error:#}"
    );
    assert!(launch.proxy.is_none());
}

#[tokio::test]
async fn a_claude_agent_through_its_proxy_gets_the_hour_long_prompt_cache_unless_it_sets_one() {
    // The launch reads this process's environment too, so the check runs in
    // one without the runner's variables.
    let root = tempfile::tempdir().unwrap();
    let output = tokio::time::timeout(
        std::time::Duration::from_secs(60),
        crate::test_support::isolated_test(
            root.path(),
            "execution::spawn::tests::prompt_cache_child",
        )
        .output(),
    )
    .await
    .expect("prompt cache check stalled")
    .unwrap();
    assert!(output.status.success(), "{}", printed(&output));
}

#[tokio::test]
#[ignore = "isolated environment launched by the prompt cache test"]
async fn prompt_cache_child() {
    if std::env::var_os("SHOAL_TEST_HELPER").is_none() {
        return;
    }
    let home = tempfile::tempdir().unwrap();
    let mut launch = launch(home.path());
    let unset = BTreeMap::new();
    assert_eq!(prompt_cache_1h(&launch, &unset), None);
    launch
        .restart_proxy(
            Some(proxy("http://127.0.0.1:9", None)),
            &claude(),
            Path::new("/"),
            &unset,
        )
        .await
        .unwrap();
    assert_eq!(prompt_cache_1h(&launch, &unset), Some(Some("1".into())));
    // The workspace's own value reaches the agent unchanged.
    let chosen = BTreeMap::from([("ENABLE_PROMPT_CACHING_1H".to_owned(), "0".into())]);
    assert_eq!(prompt_cache_1h(&launch, &chosen), None);
}

#[tokio::test]
async fn a_proxy_without_an_upstream_reads_the_environment_as_the_agent_sees_it() {
    // The variable the agent's own environment removes is the wrapper's.
    let home = tempfile::tempdir().unwrap();
    let mut launch = AgentLaunch {
        inherited: crate::env::Environment::from_iter([("ANTHROPIC_BASE_URL", "http://inherited")]),
        ..launch(home.path())
    };
    let retrying: shoal_core::proxy::Proxy = toml::from_str("").unwrap();
    let upstream = async |launch: &mut AgentLaunch| {
        let proxy = Some(retrying.clone());
        let unset = BTreeMap::new();
        launch
            .restart_proxy(proxy, &claude(), home.path(), &unset)
            .await
            .unwrap();
        launch.proxy.as_ref().unwrap().upstream.clone()
    };
    assert_eq!(upstream(&mut launch).await, "http://inherited");
    let removed = "ANTHROPIC_BASE_URL".to_owned();
    launch.environment.remove.insert(removed);
    assert_eq!(upstream(&mut launch).await, "https://api.anthropic.com");
}

/// What `launch` sets `ENABLE_PROMPT_CACHING_1H` to over the workspace's
/// `environment`, if it touches it.
fn prompt_cache_1h(
    launch: &AgentLaunch,
    environment: &BTreeMap<String, OsString>,
) -> Option<Option<OsString>> {
    let mut command = Command::new("true");
    launch.apply(&mut command, environment).unwrap();
    command
        .as_std()
        .get_envs()
        .find(|(name, _)| *name == "ENABLE_PROMPT_CACHING_1H")
        .map(|(_, value)| value.map(ToOwned::to_owned))
}

#[test]
fn an_agent_imports_shoals_python_package_after_the_search_path_it_was_given() {
    let home = tempfile::tempdir().unwrap();
    let state = Path::new("/state");
    let launch = AgentLaunch {
        python: Some(state.to_owned()),
        inherited: crate::env::Environment::from_iter([(SEARCH_PATH, "/inherited")]),
        ..launch(home.path())
    };
    let search_path = |launch: &AgentLaunch, configured: Option<&str>| {
        let mut command = Command::new("true");
        // The workspace's environment is on the command before the agent's.
        if let Some(configured) = configured {
            command.env(SEARCH_PATH, configured);
        }
        launch.apply(&mut command, &BTreeMap::new()).unwrap();
        environment_of(&command).remove(SEARCH_PATH).flatten()
    };
    let python = shoal_core::python::directory(state);
    let after = |first: &str| Some(format!("{first}:{}", python.display()).into());
    assert_eq!(search_path(&launch, None), after("/inherited"));
    assert_eq!(
        search_path(&launch, Some("/configured")),
        after("/configured")
    );
    let profiled = AgentLaunch {
        environment: crate::ai::Environment::setting(SEARCH_PATH, "/profile"),
        ..launch
    };
    assert_eq!(
        search_path(&profiled, Some("/configured")),
        after("/profile")
    );
}

/// What `command` sets and removes of its environment.
fn environment_of(command: &Command) -> BTreeMap<String, Option<OsString>> {
    (command.as_std().get_envs())
        .map(|(name, value)| {
            (
                name.to_string_lossy().into_owned(),
                value.map(std::ffi::OsStr::to_owned),
            )
        })
        .collect()
}

#[test]
fn a_chats_agent_runs_with_its_chats_identity_and_scope() {
    let paths = Paths::for_test("/fixture");
    let plan = ExecutionPlan {
        id: "execution".into(),
        space: crate::model::ExecutionSpace {
            id: "chat".into(),
            number: Default::default(),
            worktree: None,
            path: "/checkout".into(),
        },
        scope_token: shoal_protocol::scope_tokens::ScopeToken::from("chat-token"),
        setup_cmd: None,
        copy_ignored: None,
        ports: Vec::new(),
        environment: BTreeMap::from([(env::TMPDIR.to_owned(), "/tmp/chat".into())]),
        merge: None,
        unmerge: None,
        reports_signals: false,
        tier: shoal_protocol::executions::Tier::Work,
    };
    let mut command = Command::new("agent");
    configure_environment(&mut command, (&paths, &Default::default()), &plan);
    export_execution(&mut command, &paths, &plan);

    let environment = environment_of(&command);
    let set = |name: &str| environment.get(name).cloned().flatten();
    assert_eq!(set(env::SPACE), Some("chat".into()));
    assert_eq!(set(env::EXECUTION_ID), Some("execution".into()));
    assert_eq!(
        set(env::SCOPE_TOKEN),
        Some(plan.scope_token.expose().into())
    );
    assert_eq!(set(env::TMPDIR), Some("/tmp/chat".into()));
    for workspace in [env::WORKSPACE_NAME, env::WORKSPACE_PATH] {
        assert_eq!(environment.get(workspace), Some(&None), "{workspace}");
    }
}

/// A plan for a command of the workspace at `directory`.
fn workspace_plan(directory: &Path) -> ExecutionPlan {
    ExecutionPlan {
        id: "execution".into(),
        space: crate::model::ExecutionSpace {
            id: "workspace".into(),
            number: Default::default(),
            worktree: Some(crate::model::RefWorktree { branch: None }),
            path: directory.to_owned(),
        },
        scope_token: shoal_protocol::scope_tokens::ScopeToken::from("token"),
        setup_cmd: None,
        copy_ignored: None,
        ports: Vec::new(),
        environment: BTreeMap::new(),
        merge: None,
        unmerge: None,
        reports_signals: false,
        tier: shoal_protocol::executions::Tier::Work,
    }
}

#[tokio::test]
async fn a_command_runs_through_the_launcher_it_is_given() {
    let directory = tempfile::tempdir().unwrap();
    let paths = Paths::for_test(directory.path().join("state"));
    let plan = workspace_plan(directory.path());
    // A launcher that marks what it starts, then runs it in its place.
    let launcher = ["env".into(), "LAUNCHED_THROUGH=launcher".into()];
    let command = [
        "sh".into(),
        "-c".into(),
        r#"printf %s "$LAUNCHED_THROUGH" > launched"#.into(),
    ];
    let mode = Mode::Command;
    let mut child = spawn(
        (&paths, &Default::default()),
        &plan,
        &command,
        &mode,
        None,
        None,
        &launcher,
    )
    .unwrap();
    assert!(child.wait().await.unwrap().success());
    let launched = std::fs::read_to_string(directory.path().join("launched")).unwrap();
    assert_eq!(launched, "launcher");
}

/// What a detached command, a CI job's when `job`, finds in
/// `SHOAL_ADMITTED_RUN`, which its space's environment sets to `outer`, as
/// an enclosing admitted command's would.
async fn detached_admitted_run(job: bool) -> String {
    let directory = tempfile::tempdir().unwrap();
    let paths = Paths::for_test(directory.path().join("state"));
    let log = directory.path().join("log");
    let mode = Mode::Detached {
        log: log.clone(),
        job,
        jobserver: None,
        restores: Vec::new(),
        acp: None,
    };
    let command = [
        "sh".into(),
        "-c".into(),
        format!(r#"printf %s "${{{}}}""#, env::ADMITTED_RUN).into(),
    ];
    let mut plan = workspace_plan(directory.path());
    (plan.environment).insert(env::ADMITTED_RUN.to_owned(), "outer".into());
    let inherited = Default::default();
    let mut child = spawn(
        (&paths, &inherited),
        &plan,
        &command,
        &mode,
        None,
        None,
        &[],
    )
    .unwrap();
    assert!(child.wait().await.unwrap().success());
    std::fs::read_to_string(log).unwrap()
}

/// The daemon starts a job's wrapper without the variable, so the wrapper
/// starts the job in its tier's scope; the job's own `shoal run` commands
/// then stay in that scope, which counts them.
#[tokio::test]
async fn a_ci_jobs_command_counts_the_runs_inside_it() {
    assert_eq!(detached_admitted_run(true).await, "1");
    assert_eq!(detached_admitted_run(false).await, "outer");
}

#[tokio::test]
async fn the_agents_environment_cannot_remove_its_push_gate() {
    let directory = tempfile::tempdir().unwrap();
    let paths = Paths::for_test(directory.path().join("state"));
    std::fs::create_dir_all(&paths.state).unwrap();
    let repo = shoal_core::test_support::repository(directory.path(), "repo");
    shoal_core::test_support::git(
        &repo,
        &["remote", "add", "origin", "https://forge.test/o/r"],
    );
    let mut launch = launch(directory.path());
    launch.push_gate = crate::execution::agent_git::push_gate::Launch::prepare(&paths, &repo)
        .await
        .unwrap();
    launch
        .environment
        .remove
        .insert("GIT_CONFIG_SYSTEM".to_owned());
    let mut command = Command::new("git");
    command.env("GIT_CONFIG_SYSTEM", "/space/gitconfig");

    launch.apply(&mut command, &BTreeMap::new()).unwrap();

    let system =
        shoal_git::config_env::variable(&command, "GIT_CONFIG_SYSTEM", &Default::default())
            .unwrap();
    let system = Path::new(&system);
    assert!(system.starts_with(&paths.state), "{}", system.display());
    let written = std::fs::read_to_string(system).unwrap();
    assert!(written.contains("shoal::https://forge.test/"), "{written}");
}

#[tokio::test]
async fn only_a_proxy_that_supplies_a_key_replaces_the_agents_usage_account() {
    use shoal_protocol::usage::{Account, Login};

    let home = tempfile::tempdir().unwrap();
    let mut launch = launch(home.path());
    let mut plan = workspace_plan(home.path());
    plan.environment = BTreeMap::from([
        ("ANTHROPIC_API_KEY".to_owned(), "direct".into()),
        ("PROXY_KEY".to_owned(), "work".into()),
    ]);
    for (key, login, identity) in [
        (None, Login::ApiKey, "direct"),
        (Some("PROXY_KEY"), Login::Gateway, "work"),
    ] {
        let routed = proxy("http://127.0.0.1:9", key);
        launch
            .restart_proxy(Some(routed), &claude(), home.path(), &plan.environment)
            .await
            .unwrap();
        assert_eq!(
            launch.usage_account(&claude(), &plan),
            Account::new(login, identity)
        );
    }
}
