use std::fs;

use super::*;
use crate::paths::Paths;
use shoal_protocol::space_state::{SpaceSnapshot, SpaceState};

fn workspace_dir_args(
    settings: &Effective,
    name: &str,
    home: &Path,
    workspaces_dirs: &[PathBuf],
) -> Vec<OsString> {
    let name = Agent::from(name);
    let directories = dirs(settings, &name, home, workspaces_dirs);
    add_dir_args(settings, &name, &directories)
}

fn chat_dir_args(
    settings: &Effective,
    name: &str,
    home: &Path,
    chat: &Space,
    workspaces_dirs: &[PathBuf],
) -> Vec<OsString> {
    let name = Agent::from(name);
    let paths = Paths::for_test(home);
    let directories = chat_dirs(settings, &name, &paths, chat, workspaces_dirs);
    add_dir_args(settings, &name, &directories)
}

#[test]
fn agents_get_each_configured_directory_as_they_resolve_it() {
    let settings = |text: &str| {
        let config = crate::config::Config::from_toml(text).unwrap();
        config
            .resolve(&crate::config::repo::ConfigLayers::default())
            .unwrap()
    };
    let home = tempfile::tempdir().unwrap();
    let defaults = settings("");
    let tmp = fs::canonicalize("/tmp").unwrap();
    assert_eq!(
        workspace_dir_args(&defaults, "claude", home.path(), &[]),
        [OsString::from(format!("--add-dir={}", tmp.display()))]
    );
    assert_eq!(
        workspace_dir_args(&defaults, "codex", home.path(), &[]),
        [OsString::from("--add-dir"), tmp.clone().into()]
    );
    assert!(workspace_dir_args(&defaults, "pi", home.path(), &[]).is_empty());
    let configured = settings("agents.dirs = ['/tmp', '~/cache', '~/link']\n");
    let cache = home.path().join("cache");
    fs::create_dir(&cache).unwrap();
    std::os::unix::fs::symlink(&cache, home.path().join("link")).unwrap();
    assert_eq!(
        agent_dirs(&configured, home.path()),
        BTreeSet::from([tmp.clone(), fs::canonicalize(&cache).unwrap()])
    );
    assert!(agent_dirs(&settings("agents.dirs = []\n"), home.path()).is_empty());
    assert_eq!(
        workspace_dir_args(&defaults, "codex", home.path(), &["/root/repo".into()]),
        [
            OsString::from("--add-dir"),
            tmp.clone().into(),
            "--add-dir".into(),
            "/root/repo".into()
        ]
    );
}

#[test]
fn a_restored_agent_whose_mode_is_gone_gets_the_default_rules() {
    let settings = crate::config::Config::default()
        .resolve(&Default::default())
        .unwrap();
    let workspace = workspace();
    let told = |mode: &modes::ModeName| {
        restored_instruction_args(
            (&settings, crate::agents::TypedPrompts::Unavailable),
            &"claude".into(),
            &workspace,
            mode,
        )
    };
    let kept = told(&modes::ModeName::DEFAULT);
    assert!(!kept.is_empty());
    assert_eq!(told(&"removed".into()), kept);
}

fn workspace() -> crate::model::Workspace {
    serde_json::from_value(serde_json::json!({
        "space_state": {"presence": {"state": "ready"}, "agent": {"state": "none"}, "work": {"blocked": false}, "retention": []},
        "started_at": 0, "worktree_id": "id", "workdir": {"kind": "worktree", "path": "/work/topic", "id": "id", "branch": "topic"},
        "id": "id", "repository_id": "repo", "name": "topic", "branch": "topic",
        "path": "/work/topic", "state": "ready", "created_at": 0, "updated_at": 0,
        "checkout": {"state": "created", "base": {"commit": "abc"}, "git_dir": "/admin"},
    }))
    .unwrap()
}

fn chat(
    mode: impl Into<crate::config::modes::ModeName>,
    repository_id: Option<&str>,
    tmp_dir: Option<std::path::PathBuf>,
) -> Space {
    Space {
        narrowing: Default::default(),
        mode: Some(mode.into()),
        number: 1.into(),
        id: "chat-id".into(),
        repository: repository_id
            .map(|id| crate::model::SpaceRepository::without_worktree(id.into())),
        name: "talk".into(),
        links: Default::default(),
        review: Vec::new(),
        holds: Vec::new(),
        agent_state: None,
        progress: None,
        sleep: None,
        wake_at: None,
        asleep: None,
        restart: None,
        parent: None,
        children: Vec::new(),
        accesses: Vec::new(),
        workdir: crate::model::Workdir::Checkout {
            path: "/repo".into(),
        },
        space_state: SpaceState::of(&SpaceSnapshot::chat()),
        usage: None,
        job: None,
        agent: Some("codex".into()),
        started_at: crate::time::UnixTime::from_seconds(0),
        tmp_dir,
        completion: None,
        labels: Default::default(),
        coordinator_state: None,
        disposable: false,
        hidden: false,
        instead: Default::default(),
    }
}

#[test]
fn a_chat_agent_gets_its_repositorys_workspaces_and_temporary_directories() {
    let defaults = crate::config::Config::from_toml("")
        .unwrap()
        .resolve(&crate::config::repo::ConfigLayers::default())
        .unwrap();
    let home = tempfile::tempdir().unwrap();
    let tmp = fs::canonicalize("/tmp").unwrap();
    let cache = home.path().join("cache");
    fs::create_dir(&cache).unwrap();
    let chat = chat("chat", Some("repo"), Some(cache.join("chat-id")));
    let workspaces = [PathBuf::from("/root/repo")];
    assert_eq!(
        chat_dir_args(&defaults, "codex", home.path(), &chat, &workspaces),
        [
            OsString::from("--add-dir"),
            tmp.into(),
            "--add-dir".into(),
            workspaces[0].clone().into(),
            "--add-dir".into(),
            cache.join("chat-id").into()
        ]
    );
}

fn repository(id: &str, workspaces_dir: &Path) -> crate::model::Repository {
    serde_json::from_value(serde_json::json!({
        "id": id, "path": workspaces_dir.join("checkout"), "source": id,
        "number": 1, "last_used": 0, "name": null, "workspaces_dir": workspaces_dir,
    }))
    .unwrap()
}

#[test]
fn a_chat_without_a_repository_gets_every_registered_workspaces_directory() {
    let defaults = crate::config::Config::from_toml("")
        .unwrap()
        .resolve(&crate::config::repo::ConfigLayers::default())
        .unwrap();
    let home = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(home.path()).unwrap();
    let (shoal, other) = (root.join("shoal"), root.join("other"));
    fs::create_dir(&shoal).unwrap();
    std::os::unix::fs::symlink(&shoal, root.join("link")).unwrap();
    let registered = [
        repository("shoal", &root.join("link")),
        repository("other", &other),
    ];
    let given = |chat: &Space| {
        let home = AgentHome::Chat {
            chat,
            home: crate::model::ChatHome::Root(Path::new("/root")),
            repo: None,
        };
        let workspaces_dirs = home.workspaces_dirs(&registered).unwrap();
        home.dirs(
            &defaults,
            &"codex".into(),
            &Paths::for_test(&root),
            &workspaces_dirs,
        )
    };
    let tmp = fs::canonicalize("/tmp").unwrap();
    let master = chat(crate::config::modes::ModeName::ORCHESTRATE, None, None);
    let config_dir = root.join(".config/shoal");
    assert_eq!(
        given(&master),
        [tmp.clone(), shoal.clone(), other.clone(), config_dir]
    );
    let of_other = chat("chat", Some("other"), None);
    assert_eq!(given(&of_other), [tmp, other]);
    let gone = chat("chat", Some("gone"), None);
    let home = AgentHome::Chat {
        chat: &gone,
        home: crate::model::ChatHome::Root(Path::new("/root")),
        repo: None,
    };
    assert!(home.workspaces_dirs(&registered).is_err());
}

#[test]
fn workspace_and_chat_agents_start_the_mcp_servers_of_their_settings() {
    let settings = |text: &str| {
        let layers = crate::config::repo::ConfigLayers {
            worktree_file: crate::config::repo::parse(text).unwrap(),
            ..Default::default()
        };
        crate::config::Config::default().resolve(&layers).unwrap()
    };
    let user_home = tempfile::tempdir().unwrap();
    let workspace = workspace();
    let chat = chat("chat", Some("repo"), None);
    let homes = [
        AgentHome::Workspace(&workspace),
        AgentHome::Chat {
            chat: &chat,
            home: crate::model::ChatHome::Root(Path::new("/root")),
            repo: Some("repo"),
        },
    ];
    let mcp = |settings: &Effective, name: &str, space: AgentHome| -> Vec<String> {
        let args = space.args(
            settings,
            &name.into(),
            &Paths::for_test(user_home.path()),
            &[],
        );
        (args.unwrap().iter())
            .filter_map(|arg| arg.to_str())
            .filter(|arg| arg.contains("mcpServers") || arg.contains("mcp_servers"))
            .map(str::to_owned)
            .collect()
    };
    let xcode = settings("setup.presets = ['xcode']\n");
    for space in homes {
        for name in ["claude", "codex"] {
            assert!(mcp(&settings("setup.presets = ['cargo']\n"), name, space).is_empty());
            let servers = mcp(&xcode, name, space);
            assert!(
                servers.iter().any(|arg| arg.contains("xcrun")),
                "{name}: {servers:?}"
            );
        }
        assert!(mcp(&xcode, "pi", space).is_empty());
    }
    let off = settings("setup.presets = ['xcode']\n[mcp.xcode]\nenabled = false\n");
    assert!(mcp(&off, "claude", homes[0]).is_empty());
}

#[test]
fn a_workspace_agent_gets_the_worktrees_it_reads_but_not_its_own() {
    let defaults = crate::config::Config::from_toml("")
        .unwrap()
        .resolve(&crate::config::repo::ConfigLayers::default())
        .unwrap();
    let home = tempfile::tempdir().unwrap();
    let mut workspace = workspace();
    workspace.accesses = serde_json::from_value(serde_json::json!([
        {"worktree": {"id": "id", "number": 1, "path": "/work/topic"}, "access": "write",
            "hold": true},
        {"worktree": {"id": "read", "number": 2, "path": "/work/read"}, "access": "read"},
    ]))
    .unwrap();
    let dirs = AgentHome::Workspace(&workspace).dirs(
        &defaults,
        &"codex".into(),
        &Paths::for_test(home.path()),
        &[],
    );
    assert!(dirs.contains(&PathBuf::from("/work/read")), "{dirs:?}");
    assert!(!dirs.contains(&PathBuf::from("/work/topic")), "{dirs:?}");
}

#[test]
fn a_chat_without_a_repository_that_may_change_the_config_may_write_it() {
    let defaults = crate::config::Config::from_toml("")
        .unwrap()
        .resolve(&crate::config::repo::ConfigLayers::default())
        .unwrap();
    let home = tempfile::tempdir().unwrap();
    let config_home = home.path().join(".config");
    let in_chat = |mode: modes::ModeName, repository: Option<&str>, admin| {
        let mut chat = chat(mode, repository, None);
        chat.narrowing.admin = admin;
        config_dir(&defaults, &chat, &config_home)
    };
    let file = Config::path_in(&config_home);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    let directory = Some(fs::canonicalize(file.parent().unwrap()).unwrap());
    assert_eq!(in_chat(modes::ModeName::CONFIGURE, None, None), directory);
    let proposing = Some(Acting::Propose);
    assert_eq!(
        in_chat(modes::ModeName::CONFIGURE, None, proposing),
        directory
    );
    assert_eq!(in_chat(modes::ModeName::CHAT, None, None), directory);
    assert_eq!(
        in_chat(modes::ModeName::CONFIGURE, None, Some(Acting::Deny)),
        None
    );
    assert_eq!(in_chat(modes::ModeName::CHAT, Some("repo"), None), None);
}
