use super::*;
use std::os::unix::fs::PermissionsExt;

#[test]
fn invoked_path_keeps_an_installation_symlink_to_the_running_binary() {
    let root = tempfile::tempdir().unwrap();
    let keg = root.path().join("keg");
    let bin = root.path().join("bin");
    fs::create_dir_all(&keg).unwrap();
    fs::create_dir_all(&bin).unwrap();
    let binary = keg.join("shoal");
    let other = keg.join("other");
    for file in [&binary, &other] {
        fs::write(file, "").unwrap();
        fs::set_permissions(file, fs::Permissions::from_mode(0o755)).unwrap();
    }
    let link = bin.join("shoal");
    std::os::unix::fs::symlink(&binary, &link).unwrap();
    let resolve = |arg: &str| {
        invoked_path(
            Some(arg.into()),
            bin.as_os_str(),
            root.path(),
            binary.clone(),
        )
    };
    assert_eq!(resolve(link.to_str().unwrap()), link);
    assert_eq!(resolve("shoal"), link, "found on PATH");
    assert_eq!(
        resolve("bin/shoal"),
        link,
        "relative to the current directory"
    );
    assert_eq!(
        invoked_path(
            Some("shoal".into()),
            "bin".as_ref(),
            root.path(),
            binary.clone()
        ),
        link,
        "found through a relative PATH entry"
    );
    assert_eq!(resolve(other.to_str().unwrap()), binary);
    assert_eq!(resolve("missing"), binary);
    assert_eq!(
        invoked_path(None, bin.as_os_str(), root.path(), binary.clone()),
        binary
    );
}

#[test]
fn an_invoked_path_changes_once_an_upgrade_replaces_or_removes_its_file() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("shoal");
    fs::write(&path, "old").unwrap();
    let invoked = Invoked::at(path.clone());
    assert!(invoked.unchanged());

    fs::remove_file(&path).unwrap();
    assert!(
        !invoked.unchanged(),
        "a removed release is no longer invoked"
    );
    fs::write(&path, "new").unwrap();
    assert!(!invoked.unchanged(), "an upgrade put another binary there");
}

#[test]
fn an_invoked_path_missing_at_the_handover_is_never_unchanged() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("shoal");
    let invoked = Invoked::at(path.clone());
    fs::write(&path, "installed later").unwrap();
    assert!(!invoked.unchanged());
}

#[test]
fn a_running_executable_an_update_removed_names_the_cause() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("shoal");
    fs::write(&path, "").unwrap();
    assert_eq!(still_there(path.clone()).unwrap(), path);

    let deleted = temp.path().join("shoal (deleted)");
    let error = still_there(deleted).unwrap_err().to_string();
    assert!(
        error.contains("an update replaced or removed it"),
        "{error}"
    );
}
