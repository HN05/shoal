use super::*;
use crate::config::{Config, Shared};
use crate::paths::Paths;
use shoal_protocol::keep_awake::KeepAwake;

#[test]
fn a_boolean_or_on_keep_awake_becomes_its_level_keeping_the_comment() {
    let text = "[machine]\nkeep_awake = true # while agents work\nload = 'light'\n";
    assert_eq!(
        upgrade(text).unwrap(),
        "[machine]\nkeep_awake = \"always\" # while agents work\nload = 'light'\n"
    );
    let on = upgrade("[machine]\nkeep_awake = 'on'\n").unwrap();
    assert_eq!(on, "[machine]\nkeep_awake = \"always\"\n");
    let dotted = upgrade("machine.keep_awake = false\n").unwrap();
    assert_eq!(dotted, "machine.keep_awake = \"off\"\n");
    assert_eq!(upgrade("[machine]\nkeep_awake = 'finish'\n"), None);
}

#[test]
fn the_hub_tables_auto_update_moves_to_the_machine_table() {
    let text = "[machine]\nload = 'light'\n\n[machine.hub]\nenabled = true\nauto_update = false\n";
    let upgraded = upgrade(text).unwrap();
    assert_eq!(
        upgraded,
        "[machine]\nload = 'light'\nauto_update = false\n\n[machine.hub]\nenabled = true\n"
    );
    let alone = upgrade("[machine.hub]\nauto_update = false\n").unwrap();
    assert_eq!(alone, "[machine]\nauto_update = false\n");
    let both = upgrade("[machine]\nauto_update = true\n[machine.hub]\nauto_update = false\n");
    assert_eq!(both.unwrap(), "[machine]\nauto_update = true\n");
    assert_eq!(upgrade("[machine]\nauto_update = false\n"), None);
}

#[test]
fn the_cpu_stop_thresholds_go_keeping_cpu_warnings() {
    let text = "[machine.overload.cpu]\nenabled = true\nused_percent = 90 # stop\nsustained_seconds = 300\n\n[machine.overload.recovery]\ncpu_used_percent = 75\nsustained_seconds = 60\n";
    assert_eq!(
        upgrade(text).unwrap(),
        "[machine.overload.cpu]\nenabled = true\n\n[machine.overload.recovery]\nsustained_seconds = 60\n"
    );
    let dotted = upgrade("[machine]\noverload.cpu.used_percent = 90\n").unwrap();
    assert_eq!(dotted, "[machine]\n");
    assert_eq!(upgrade("[machine.overload.cpu]\nenabled = true\n"), None);
}

#[test]
fn runtime_loading_applies_existing_migrations_without_changing_files() {
    let home = tempfile::tempdir().unwrap();
    let paths = Paths::for_test(home.path());
    let own = "[machine]\nkeep_awake = true\n";
    crate::test_support::write_beside_global_config(&paths, "config.toml", own);
    let shared = "[machine]\nkeep_awake = false\n";
    crate::test_support::write_beside_global_config(&paths, "shared/config.toml", shared);
    let machine = Config::load(&paths).unwrap().machine;
    assert_eq!(machine.keep_awake, KeepAwake::Always);
    let saved = |path| std::fs::read_to_string(path).unwrap();
    assert_eq!(saved(Config::path(&paths)), own);
    assert_eq!(saved(Shared::path(&paths)), shared);
}

#[test]
fn a_file_left_unwritten_fails_to_load_naming_the_levels() {
    let paths = Paths::for_test("/home/test");
    for unwritten in ["true", "'on'"] {
        let text = format!("[machine]\nkeep_awake = {unwritten}\n");
        let error = format!("{:#}", Config::parse(&text, &paths).unwrap_err());
        assert!(error.contains("\"always\""), "{error}");
    }
}

#[test]
fn a_load_under_the_edit_locks_applies_existing_migrations_in_memory() {
    let home = tempfile::tempdir().unwrap();
    let paths = Paths::for_test(home.path());
    let own = "[machine]\nkeep_awake = true\n";
    crate::test_support::write_beside_global_config(&paths, "config.toml", own);
    let machine = Config::load_settled(&paths).unwrap().machine;
    assert_eq!(machine.keep_awake, KeepAwake::Always);
}

#[test]
fn moving_a_relative_symlink_keeps_the_same_settings_file() {
    let home = tempfile::tempdir().unwrap();
    let paths = Paths::for_test(home.path());
    crate::test_support::write_beside_global_config(&paths, "settings", "# offline edit");
    let previous = Config::path(&paths).with_file_name("shared.toml");
    std::os::unix::fs::symlink("settings", &previous).unwrap();
    Config::load(&paths).unwrap();
    let current = Shared::path(&paths);
    assert_eq!(
        current.canonicalize().unwrap(),
        previous.with_file_name("settings").canonicalize().unwrap()
    );
    assert!(!previous.is_symlink());
}
