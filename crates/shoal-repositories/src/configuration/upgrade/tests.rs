use super::*;

#[test]
fn restarting_the_split_keeps_the_synced_file_and_any_local_override() -> Result<()> {
    let root = tempfile::tempdir()?;
    let directory = root.path();
    let local = repo::local_config_path(directory);
    let shared = repo::shared_config_path(directory);
    std::fs::create_dir(directory.join(repo::LOCAL_DIR))?;
    let synced = "[runner]\nenabled = true\n";
    std::fs::write(&local, synced)?;
    move_settings(directory)?;
    assert!(!local.exists());
    assert_eq!(std::fs::read_to_string(&shared)?, synced);
    let machine = "[runner]\nenabled = false\n";
    std::fs::write(&local, machine)?;
    move_settings(directory)?;
    assert_eq!(std::fs::read_to_string(shared)?, synced);
    assert_eq!(std::fs::read_to_string(local)?, machine);
    Ok(())
}

#[test]
fn a_failed_split_leaves_the_synced_settings_for_retry() -> Result<()> {
    let root = tempfile::tempdir()?;
    let directory = root.path();
    let local = repo::local_config_path(directory);
    let shared = repo::shared_config_path(directory);
    std::fs::create_dir(directory.join(repo::LOCAL_DIR))?;
    std::fs::write(&local, "runner.enabled = true")?;
    let lock = local.with_extension("toml.lock");
    std::fs::create_dir(&lock)?;
    move_settings(directory).unwrap_err();
    assert!(local.exists());
    std::fs::remove_dir(lock)?;
    move_settings(directory)?;
    assert_eq!(std::fs::read_to_string(shared)?, "runner.enabled = true");
    Ok(())
}
