use super::*;
use crate::{config::Config, paths::Paths};

#[test]
fn replace_keeps_the_replaced_file_as_a_backup() {
    let home = tempfile::tempdir().unwrap();
    let paths = Paths::for_test(home.path());
    let path = Config::path(&paths);
    let edited = "agents.default = 'claude'\n";
    crate::test_support::write_beside_global_config(&paths, "config.toml", edited);
    let (same, backup) = replace(path.clone(), "template\n").unwrap();
    let backup = backup.unwrap();
    assert!(same == path && backup == home.path().join(".config/shoal/config.toml.backup"));
    assert_eq!(std::fs::read_to_string(&backup).unwrap(), edited);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "template\n");
    std::fs::remove_file(&path).unwrap();
    assert_eq!(replace(path.clone(), "template\n").unwrap().1, None);
    assert_eq!(std::fs::read_to_string(&backup).unwrap(), edited);
}
