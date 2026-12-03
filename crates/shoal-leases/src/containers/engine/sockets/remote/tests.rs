use super::*;

fn texts<const N: usize>(texts: [&str; N]) -> Vec<String> {
    texts.map(str::to_owned).to_vec()
}

#[test]
fn the_last_file_that_sets_remote_decides() {
    assert_eq!(remote(&[]), Some(false));
    let remote_mode = "[engine]\nremote = true\n";
    let unset =
        "[engine]\ncgroup_manager = \"systemd\"\n[network]\nnetwork_backend = \"netavark\"\n";
    assert_eq!(remote(&texts([remote_mode, unset])), Some(true));
    assert_eq!(
        remote(&texts([remote_mode, "[engine]\nremote = false\n"])),
        Some(false)
    );
    assert_eq!(remote(&texts([unset])), Some(false));
}

#[test]
fn a_file_that_does_not_parse_leaves_the_mode_unknown() {
    assert_eq!(remote(&texts(["[engine\nremote = true"])), None);
    assert_eq!(remote(&texts(["[engine]\nremote = \"yes\"\n"])), None);
}

#[tokio::test]
async fn containers_conf_replaces_the_files_and_its_override_comes_last() {
    let dir = tempfile::tempdir().unwrap();
    let local = dir.path().join("local.conf");
    std::fs::write(&local, "[engine]\nremote = false\n").unwrap();
    let remote_mode = dir.path().join("remote.conf");
    std::fs::write(&remote_mode, "[engine]\nremote = true\n").unwrap();
    let only: Environment = [("CONTAINERS_CONF", &local)].into_iter().collect();
    assert_eq!(configured(&only).await, Some(false));
    let overridden: Environment = [
        ("CONTAINERS_CONF", &local),
        ("CONTAINERS_CONF_OVERRIDE", &remote_mode),
    ]
    .into_iter()
    .collect();
    assert_eq!(configured(&overridden).await, Some(true));
}

#[tokio::test]
async fn the_users_drop_ins_follow_their_file_in_name_order() {
    let config = tempfile::tempdir().unwrap();
    let containers = config.path().join("containers");
    std::fs::create_dir_all(containers.join("containers.conf.d")).unwrap();
    std::fs::write(
        containers.join("containers.conf"),
        "[engine]\nremote = false\n",
    )
    .unwrap();
    let drop_ins = containers.join("containers.conf.d");
    std::fs::write(drop_ins.join("10-remote.conf"), "[engine]\nremote = true\n").unwrap();
    std::fs::write(drop_ins.join("20-other.conf"), "[engine]\nenv = []\n").unwrap();
    std::fs::write(drop_ins.join("30-notes.txt"), "not toml").unwrap();
    let environment: Environment = [("XDG_CONFIG_HOME", config.path())].into_iter().collect();
    let files = config_files(&environment).await;
    let users: Vec<&PathBuf> = files
        .iter()
        .filter(|file| file.starts_with(&containers))
        .collect();
    assert_eq!(
        users,
        [
            &containers.join("containers.conf"),
            &drop_ins.join("10-remote.conf"),
            &drop_ins.join("20-other.conf"),
        ]
    );
}
