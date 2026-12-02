use super::*;
use crate::model::{RefWorktree, Workspace};
use shoal_ids::space_ids::SpaceId;

#[test]
fn agents_default_to_json_unless_their_launcher_carries_a_setting() {
    for setting in [None, Some("")] {
        assert_eq!(
            agent_output_under(setting.map(OsStr::new)),
            Some((OUTPUT, "json"))
        );
    }
    for setting in ["text", "invalid"] {
        assert_eq!(agent_output_under(Some(OsStr::new(setting))), None);
    }
}

fn path_of(command: &Command) -> Option<OsString> {
    command
        .as_std()
        .get_envs()
        .find(|(name, _)| *name == "PATH")
        .and_then(|(_, value)| value.map(OsStr::to_owned))
}

#[test]
fn preset_directories_go_first_on_the_path_a_process_gets() {
    let mut command = Command::new("true");
    command.env("PATH", "/usr/bin:/bin");
    let values = BTreeMap::from([
        (PATH_PREFIX.to_owned(), OsString::from("/cache/xcode/bin")),
        ("GOFLAGS".to_owned(), OsString::from("-trimpath")),
    ]);
    apply_configured(&mut command, &values);
    assert_eq!(path_of(&command).unwrap(), "/cache/xcode/bin:/usr/bin:/bin");
    assert!(
        command
            .as_std()
            .get_envs()
            .all(|(name, _)| name != PATH_PREFIX)
    );
    // A later step, such as the agent account's wrappers, goes before it.
    prepend_path(&mut command, OsStr::new("/wrappers"));
    assert_eq!(
        path_of(&command).unwrap(),
        "/wrappers:/cache/xcode/bin:/usr/bin:/bin"
    );
}

#[test]
fn configured_values_render_identity_and_only_reserved_ports_once() {
    let workspace = Workspace::new_record(
        "repo".into(),
        "task".into(),
        PathBuf::from("/tmp/{repo}/$(false) 日本語"),
        crate::model::Head::Branch("feature/session".into()),
        crate::state::WorkspaceState::Ready,
    );
    let ports = vec![PortReservation {
        workspace_id: workspace.id.clone(),
        name: "web".into(),
        port: 3000,
        env_var: "WEB_PORT".into(),
        reason: None,
    }];
    let values = BTreeMap::from([
        ("SESSION".into(), "{repo}:{workspace}:{branch}".into()),
        ("PROFILE".into(), "{workspace_path}/profile:{path}".into()),
        (
            "URL".into(),
            "http://localhost:{port.web}/{port.missing}".into(),
        ),
        ("GOCACHE".into(), "{cache.go}:{cache.missing}".into()),
        (
            "LITERAL".into(),
            "$HOME $(false) {unknown} {SESSION}".into(),
        ),
        ("EMPTY".into(), "".into()),
    ]);
    let caches = BTreeMap::from([("go".into(), PathBuf::from("/tmp/.caches/{cache.go}"))]);
    let rendered = render_configured_environment(
        &values,
        &workspace,
        Some("project-{workspace}"),
        &ports,
        &caches,
        None,
    );
    assert_eq!(
        rendered["SESSION"],
        "project-{workspace}:$(false) 日本語:feature/session"
    );
    assert_eq!(
        rendered["PROFILE"],
        "/tmp/{repo}/$(false) 日本語/profile:/tmp/{repo}/$(false) 日本語"
    );
    assert_eq!(rendered["URL"], "http://localhost:3000/{port.missing}");
    assert_eq!(
        rendered["GOCACHE"],
        "/tmp/.caches/{cache.go}:{cache.missing}"
    );
    assert_eq!(rendered["LITERAL"], "$HOME $(false) {unknown} {SESSION}");
    assert_eq!(rendered["EMPTY"], "");
}

#[test]
fn the_temporary_directory_is_tmpdir_unless_env_sets_it() {
    let workspace = Workspace::new_record(
        "repo".into(),
        "worker".into(),
        PathBuf::from("/work"),
        crate::model::Head::Branch("worker".into()),
        crate::state::WorkspaceState::Ready,
    );
    let tmp_dir = Path::new("/root/repo/.tmp/id");
    let render = |values: &BTreeMap<String, String>| {
        render_configured_environment(
            values,
            &workspace,
            Some("repo"),
            &[],
            &BTreeMap::new(),
            Some(tmp_dir),
        )
    };
    assert_eq!(render(&BTreeMap::new())[TMPDIR], tmp_dir.as_os_str());
    let configured = BTreeMap::from([(TMPDIR.into(), "{workspace_path}/tmp".into())]);
    assert_eq!(render(&configured)[TMPDIR], "/work/tmp");
}

#[test]
fn configured_paths_preserve_non_utf8_bytes() {
    use std::os::unix::ffi::{OsStrExt, OsStringExt};
    let workspace = Workspace::new_record(
        "repo".into(),
        "worker".into(),
        PathBuf::from(OsString::from_vec(b"/tmp/\xff".to_vec())),
        crate::model::Head::Branch("worker".into()),
        crate::state::WorkspaceState::Ready,
    );
    let values = BTreeMap::from([("PROFILE".into(), "{workspace_path}/profile".into())]);
    let rendered = render_configured_environment(
        &values,
        &workspace,
        Some("repo"),
        &[],
        &BTreeMap::new(),
        None,
    );
    assert_eq!(
        rendered["PROFILE"].as_os_str(),
        OsStr::from_bytes(b"/tmp/\xff/profile")
    );
}

/// A chat of the repository `repository_id`, or of none, that works in
/// `/repo`.
fn chat(repository_id: Option<&str>) -> crate::model::Space {
    serde_json::from_value(serde_json::json!({
        "id": "chat", "number": 1, "repository_id": repository_id, "name": "talk",
        "space_state": {"presence": {"state": "ready"}, "agent": {"state": "none"}, "work": {"blocked": false}, "retention": []},
        "running": true, "kind": "chat", "workdir": {"kind": "checkout", "path": "/repo"},
        "started_at": 0,
    }))
    .unwrap()
}

/// A configured value for each placeholder a chat may or may not fill.
fn chat_values() -> BTreeMap<String, String> {
    BTreeMap::from([
        ("PROFILE".into(), "{path}/profile".into()),
        ("SESSION".into(), "{workspace}".into()),
        ("WORKTREE".into(), "{workspace_path}".into()),
        ("BRANCH".into(), "x-{branch}".into()),
        ("URL".into(), "http://localhost:{port.web}".into()),
        ("PROJECT".into(), "{repo}".into()),
        ("GOCACHE".into(), "{cache.go}".into()),
        ("LITERAL".into(), "{unknown}".into()),
    ])
}

#[test]
fn a_chat_leaves_unset_what_names_a_worktree() {
    let caches = BTreeMap::from([("go".into(), PathBuf::from("/caches/go"))]);
    let rendered = render_configured_environment(
        &chat_values(),
        &chat(Some("repo")),
        Some("project"),
        &[],
        &caches,
        Some(Path::new("/tmp/chat")),
    );
    let expected = BTreeMap::from([
        (TMPDIR.to_owned(), OsString::from("/tmp/chat")),
        ("PROFILE".to_owned(), "/repo/profile".into()),
        ("PROJECT".to_owned(), "project".into()),
        ("GOCACHE".to_owned(), "/caches/go".into()),
        ("LITERAL".to_owned(), "{unknown}".into()),
    ]);
    assert_eq!(rendered, expected);
}

#[test]
fn a_chat_without_a_repository_leaves_its_fields_unset_too() {
    let rendered = render_configured_environment(
        &chat_values(),
        &chat(None),
        None,
        &[],
        &BTreeMap::new(),
        None,
    );
    let expected = BTreeMap::from([
        ("PROFILE".to_owned(), OsString::from("/repo/profile")),
        ("LITERAL".to_owned(), "{unknown}".into()),
    ]);
    assert_eq!(rendered, expected);
}

/// The variables `command` sets, with `None` for those it removes.
fn applied(command: &Command) -> BTreeMap<String, Option<String>> {
    (command.as_std().get_envs())
        .map(|(name, value)| {
            let value = value.map(|value| value.to_string_lossy().into_owned());
            (name.to_string_lossy().into_owned(), value)
        })
        .collect()
}

#[test]
fn every_space_names_itself_and_only_a_worktree_keeps_its_variables() {
    let paths = Paths::for_test(Path::new("/tmp/root"));
    let space = |worktree| ExecutionSpace {
        id: SpaceId::from("space"),
        number: Default::default(),
        worktree,
        path: PathBuf::from("/work/fix-login"),
    };
    let mut command = Command::new("true");
    apply_space_identity(
        &mut command,
        &space(Some(RefWorktree { branch: None })),
        &paths,
    );
    let workspace = applied(&command);
    assert_eq!(workspace[SPACE].as_deref(), Some("space"));
    assert_eq!(workspace[WORKSPACE_NAME].as_deref(), Some("fix-login"));
    assert!(!workspace.contains_key(WORKSPACE_PATH));
    let mut command = Command::new("true");
    apply_space_identity(&mut command, &space(None), &paths);
    let chat = applied(&command);
    assert_eq!(chat[SPACE].as_deref(), Some("space"));
    for dropped in [
        WORKSPACE_PATH,
        WORKSPACE_NAME,
        RESERVED_PORT_ENV,
        EXECUTION_ID,
    ] {
        assert_eq!(chat[dropped], None, "{dropped}");
    }
}
