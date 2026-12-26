use super::*;
use serde_json::Value;
use std::fs;

#[test]
fn trust_updates_preserve_existing_permissions() {
    use std::os::unix::fs::PermissionsExt;
    let root = tempfile::tempdir().unwrap();
    let config = root.path().join("config");
    let workspace = root.path().join("workspace");
    fs::create_dir(&workspace).unwrap();
    for claude in [false, true] {
        fs::write(&config, if claude { "{}" } else { "" }).unwrap();
        fs::set_permissions(&config, fs::Permissions::from_mode(0o640)).unwrap();
        if claude {
            trust_claude_workspace(&config, &workspace).unwrap();
        } else {
            trust_codex_workspace(&config, &workspace).unwrap();
        }
        assert_eq!(
            fs::metadata(&config).unwrap().permissions().mode() & 0o777,
            0o640
        );
    }
}

#[test]
fn cleanup_removes_trust_fields_but_preserves_project_settings() {
    let dir = tempfile::tempdir().unwrap();
    let workspace = dir.path().join("workspace");
    let other = dir.path().join("other");
    fs::create_dir(&workspace).unwrap();
    fs::create_dir(&other).unwrap();
    let workspace = fs::canonicalize(workspace).unwrap();
    let other = fs::canonicalize(other).unwrap();
    let paths = vec![workspace.clone()];

    let claude = dir.path().join("claude.json");
    fs::write(
        &claude,
        serde_json::to_vec(&json!({
            "projects": {
                workspace.to_str().unwrap(): {
                    "hasTrustDialogAccepted": true,
                    "allowedTools": ["Bash"]
                },
                other.to_str().unwrap(): {"hasTrustDialogAccepted": true}
            }
        }))
        .unwrap(),
    )
    .unwrap();
    assert!(remove_claude_trust(&claude, &paths).unwrap());
    let root: Value = serde_json::from_str(&fs::read_to_string(&claude).unwrap()).unwrap();
    assert_eq!(
        root["projects"][workspace.to_str().unwrap()]["allowedTools"],
        json!(["Bash"])
    );
    assert!(root["projects"][workspace.to_str().unwrap()]["hasTrustDialogAccepted"].is_null());
    assert_eq!(
        root["projects"][other.to_str().unwrap()]["hasTrustDialogAccepted"],
        true
    );

    let codex = dir.path().join("codex.toml");
    fs::write(
            &codex,
            format!(
                "[projects]\n{} = {{ trust_level = 'trusted', custom = 42 }}\n{} = {{ trust_level = 'trusted' }}\n",
                toml_edit::Key::new(workspace.to_str().unwrap()),
                toml_edit::Key::new(other.to_str().unwrap())
            ),
        )
        .unwrap();
    assert!(remove_codex_trust(&codex, &paths).unwrap());
    let root: toml::Value = toml::from_str(&fs::read_to_string(&codex).unwrap()).unwrap();
    assert_eq!(
        root["projects"][workspace.to_str().unwrap()]["custom"].as_integer(),
        Some(42)
    );
    assert!(
        root["projects"][workspace.to_str().unwrap()]
            .get("trust_level")
            .is_none()
    );
    assert_eq!(
        root["projects"][other.to_str().unwrap()]["trust_level"].as_str(),
        Some("trusted")
    );
}

#[test]
fn concurrent_trust_updates_keep_every_workspace() {
    for claude in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("codex/config.toml");
        let workspaces: Vec<_> = (0..8)
            .map(|index| {
                let path = dir.path().join(format!("workspace-{index}"));
                fs::create_dir(&path).unwrap();
                fs::canonicalize(path).unwrap()
            })
            .collect();
        let barrier = std::sync::Barrier::new(workspaces.len());
        std::thread::scope(|scope| {
            for path in &workspaces {
                scope.spawn(|| {
                    barrier.wait();
                    if claude {
                        trust_claude_workspace(&config, path).unwrap();
                    } else {
                        trust_codex_workspace(&config, path).unwrap();
                    }
                });
            }
        });
        let text = fs::read_to_string(config).unwrap();
        let root: Value = if claude {
            serde_json::from_str(&text).unwrap()
        } else {
            serde_json::to_value(toml::from_str::<toml::Value>(&text).unwrap()).unwrap()
        };
        for path in workspaces {
            let project = &root["projects"][path.to_str().unwrap()];
            if claude {
                assert_eq!(project["hasTrustDialogAccepted"], true);
            } else {
                assert_eq!(project["trust_level"], "trusted");
            }
        }
    }
}

#[test]
fn codex_trust_preserves_settings_and_comments() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("config.toml");
    let workspace = dir.path().join("ws.with 'quotes' and \"quotes\"");
    fs::create_dir(&workspace).unwrap();
    let key = fs::canonicalize(&workspace).unwrap();
    let key = key.to_str().unwrap();
    let original = format!(
        "# Keep my settings\nmodel = 'custom'\n[projects]\n'/other' = {{ trust_level = 'untrusted' }}\n{} = {{ trust_level = 'untrusted', custom = 42 }}\n",
        toml_edit::Key::new(key)
    );
    fs::write(&config, &original).unwrap();
    assert!(trust_codex_workspace(&config, &workspace).unwrap());
    let text = fs::read_to_string(&config).unwrap();
    assert!(text.starts_with("# Keep my settings\nmodel = 'custom'\n"));
    let root: toml::Value = toml::from_str(&text).unwrap();
    assert_eq!(
        root["projects"][key]["trust_level"].as_str(),
        Some("trusted")
    );
    assert_eq!(root["projects"][key]["custom"].as_integer(), Some(42));
    assert_eq!(
        root["projects"]["/other"]["trust_level"].as_str(),
        Some("untrusted")
    );
    assert!(!trust_codex_workspace(&config, &workspace).unwrap());
    assert_eq!(fs::read_to_string(&config).unwrap(), text);
    for bad in [
        "invalid TOML".to_owned(),
        "projects = []".to_owned(),
        format!("[projects]\n{} = 1", toml_edit::Key::new(key)),
    ] {
        fs::write(&config, &bad).unwrap();
        assert!(trust_codex_workspace(&config, &workspace).is_err());
        assert_eq!(fs::read_to_string(&config).unwrap(), bad);
    }
}

/// Each tool's trust follows a symlinked config to the file it names, which
/// a change replaces, leaving the link, and a removal under the lock an
/// addition takes.
#[test]
fn trust_changes_follow_a_config_symlink() {
    for (trust, empty, file) in [
        (&CLAUDE_CODE, "{}", ".claude.json"),
        (&CODEX, "", "config.toml"),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("dotfiles").join(file);
        fs::create_dir(config.parent().unwrap()).unwrap();
        fs::write(&config, empty).unwrap();
        let link = dir.path().join(file);
        std::os::unix::fs::symlink(&config, &link).unwrap();
        let workspace = dir.path().join("ws");
        fs::create_dir(&workspace).unwrap();
        let key = fs::canonicalize(&workspace).unwrap();

        assert!((trust.add)(&link, &workspace).unwrap(), "{}", trust.tool);
        assert!(link.is_symlink(), "{}", trust.tool);
        let trusted = fs::read_to_string(&config).unwrap();
        assert!(trusted.contains(key.to_str().unwrap()), "{}", trust.tool);
        assert!(
            (trust.remove)(&link, std::slice::from_ref(&key)).unwrap(),
            "{}",
            trust.tool
        );
        assert!(link.is_symlink(), "{}", trust.tool);
        let untrusted = fs::read_to_string(&config).unwrap();
        assert!(!untrusted.contains(key.to_str().unwrap()), "{}", trust.tool);
        let mut locks: Vec<_> = (fs::read_dir(dir.path().join("dotfiles")).unwrap())
            .map(|entry| entry.unwrap().file_name())
            .collect();
        locks.retain(|name| name.to_string_lossy().ends_with(".shoal-lock"));
        assert_eq!(locks.len(), 1, "{}: {locks:?}", trust.tool);
        assert!(!dir.path().join(format!("{file}.shoal-lock")).exists());
    }
}

#[test]
fn claude_trust_adds_the_project_once_and_preserves_other_settings() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("config/.claude.json");
    let workspace = dir.path().join("ws");
    fs::create_dir(&workspace).unwrap();
    assert!(trust_claude_workspace(&config, &workspace).unwrap());
    let root: Value = serde_json::from_str(&fs::read_to_string(&config).unwrap()).unwrap();
    let key = fs::canonicalize(&workspace).unwrap();
    assert_eq!(
        root["projects"][key.to_str().unwrap()]["hasTrustDialogAccepted"],
        true
    );
    fs::write(
            &config,
            r#"{"numStartups": 3, "projects": {"/other": {"allowedTools": ["Bash"], "hasTrustDialogAccepted": false}}}"#,
        )
        .unwrap();
    assert!(trust_claude_workspace(&config, &workspace).unwrap());
    assert!(!trust_claude_workspace(&config, &workspace).unwrap());
    let root: Value = serde_json::from_str(&fs::read_to_string(&config).unwrap()).unwrap();
    assert_eq!(root["numStartups"], 3);
    assert_eq!(root["projects"]["/other"]["allowedTools"], json!(["Bash"]));
    assert_eq!(root["projects"]["/other"]["hasTrustDialogAccepted"], false);
    let key = fs::canonicalize(&workspace).unwrap();
    assert_eq!(
        root["projects"][key.to_str().unwrap()]["hasTrustDialogAccepted"],
        true
    );
    fs::write(&config, "{not json").unwrap();
    assert!(trust_claude_workspace(&config, &workspace).is_err());
    fs::write(&config, r#"{"projects": []}"#).unwrap();
    assert!(trust_claude_workspace(&config, &workspace).is_err());
}

#[test]
fn a_move_trusts_the_new_path_only_where_the_old_one_was_trusted() {
    let home = tempfile::tempdir().unwrap();
    let home = fs::canonicalize(home.path()).unwrap();
    let (old, new, untrusted) = (home.join("old"), home.join("new"), home.join("elsewhere"));
    fs::create_dir(&new).unwrap();
    let claude = home.join(".claude.json");
    let projects = json!({"projects": {old.to_str().unwrap(): {"hasTrustDialogAccepted": true}}});
    fs::write(&claude, projects.to_string()).unwrap();

    let moves = [(old.clone(), new.clone()), (untrusted, home.join("unused"))];
    let warnings = move_repository_trust(&home, &moves, &[]);
    assert_eq!(warnings, Vec::<String>::new());
    let root: Value = serde_json::from_str(&fs::read_to_string(&claude).unwrap()).unwrap();
    assert_eq!(
        root["projects"],
        json!({new.to_str().unwrap(): {"hasTrustDialogAccepted": true}})
    );
    assert!(!home.join(".codex/config.toml").exists());
}

#[test]
fn a_launch_trusts_each_added_directory_its_repository_does_not_cover() {
    let root = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(root.path()).unwrap();
    let (checkout, workspaces, elsewhere) = (
        root.join("checkout"),
        root.join("shoal/repo"),
        root.join("tmp"),
    );
    let repository: Repository = serde_json::from_value(json!({
        "id": "r", "path": checkout, "source": checkout, "number": 1, "last_used": 0,
        "workspaces_dir": workspaces,
    }))
    .unwrap();
    let chat_tmp = workspaces.join(".tmp/chat");
    let placed = root.join("placed");
    let added = [elsewhere.clone(), chat_tmp, workspaces.clone()];

    let worktree = workspaces.join("fix");
    assert_eq!(
        CLAUDE_CODE.launch_paths(Some(&repository), &worktree, &added),
        [checkout.clone(), workspaces.clone(), elsewhere.clone()]
    );
    assert_eq!(
        CLAUDE_CODE.launch_paths(Some(&repository), &placed, &added),
        [
            checkout.clone(),
            workspaces.clone(),
            placed.clone(),
            elsewhere.clone()
        ]
    );
    let below = root.join("chats/.tmp/chat");
    assert_eq!(
        CLAUDE_CODE.launch_paths(None, &root.join("chats"), &[below, elsewhere.clone()]),
        [root.join("chats"), elsewhere.clone()]
    );
    assert_eq!(
        CODEX.launch_paths(Some(&repository), &placed, &added),
        [checkout, workspaces, placed]
    );
}

#[test]
fn a_launch_keeps_its_config_for_each_repository_whose_workspaces_it_trusts() {
    let root = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(root.path()).unwrap();
    let repository = |id: &str, workspaces: &Path| -> Repository {
        serde_json::from_value(json!({
            "id": id, "path": workspaces.join("checkout"), "source": id,
            "number": 1, "last_used": 0, "workspaces_dir": workspaces,
        }))
        .unwrap()
    };
    let (inside, outside) = (root.join("chats/inside"), root.join("elsewhere"));
    let registered = [
        repository("inside", &inside),
        repository("outside", &outside),
    ];
    let trusted = CLAUDE_CODE.launch_paths(
        None,
        &root.join("chats"),
        &[inside.clone(), outside.clone()],
    );
    // The chat's own entry covers the workspaces inside it, which a removal
    // of their repository leaves trusted.
    let kept: Vec<_> = (repositories_trusted(&registered, &trusted).into_iter())
        .map(|repository| repository.id.to_string())
        .collect();
    assert_eq!(kept, ["outside"]);
}
