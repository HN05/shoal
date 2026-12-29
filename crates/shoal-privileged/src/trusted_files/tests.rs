use std::{
    fs,
    os::unix::fs::{PermissionsExt as _, symlink},
    path::PathBuf,
};

use tempfile::TempDir;

use super::*;

const LIMIT: u64 = 16;

fn directory() -> (TempDir, PathBuf) {
    let directory = tempfile::tempdir().unwrap();
    let file = directory.path().join("file");
    fs::write(&file, "text").unwrap();
    set_mode(&file, 0o600);
    (directory, file)
}

fn set_mode(path: &Path, mode: u32) {
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
}

fn read_own(path: &Path) -> Result<String> {
    read(path, Owner::this_user(), LIMIT)
}

#[test]
fn a_file_only_its_owner_writes_to_is_read() {
    let (_directory, file) = directory();
    assert_eq!(read_own(&file).unwrap(), "text");
}

#[test]
fn a_file_or_directory_others_can_change_is_refused() {
    let (directory, file) = directory();
    for (path, mode, restored) in [
        (file.as_path(), 0o620, 0o600),
        (&file, 0o602, 0o600),
        (directory.path(), 0o770, 0o700),
        (directory.path(), 0o707, 0o700),
    ] {
        set_mode(path, mode);
        assert!(read_own(&file).is_err(), "{path:?} {mode:o}");
        set_mode(path, restored);
        assert!(read_own(&file).is_ok(), "{path:?} {restored:o}");
    }
}

#[test]
fn another_users_file_is_refused() {
    let (_directory, file) = directory();
    let another = Owner(Owner::this_user().0 + 1);
    let error = read(&file, another, LIMIT).unwrap_err();
    assert!(format!("{error:#}").contains("owns it"), "{error:#}");
}

#[test]
fn links_pipes_and_long_files_are_refused() {
    let (directory, file) = directory();
    let link = directory.path().join("link");
    symlink(&file, &link).unwrap();
    assert!(read_own(&link).is_err());
    let linked_directory = directory.path().join("linked");
    symlink(directory.path(), &linked_directory).unwrap();
    assert!(read_own(&linked_directory.join("file")).is_err());

    let pipe = directory.path().join("pipe");
    let mode = Mode::RUSR | Mode::WUSR;
    rustix::fs::mknodat(CWD, &pipe, FileType::Fifo, mode, 0).unwrap();
    assert!(read_own(&pipe).is_err());

    fs::write(&file, "x".repeat(17)).unwrap();
    assert!(read_own(&file).is_err());
}

#[test]
fn a_replacement_survives_what_a_crash_left() {
    let (directory, file) = directory();
    fs::write(directory.path().join("file.new"), "half").unwrap();
    let trusted = TrustedDirectory::open(directory.path(), Owner::this_user()).unwrap();

    trusted.replace("file", b"next").unwrap();

    assert_eq!(fs::read_to_string(&file).unwrap(), "next");
    let mode = fs::metadata(&file).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
    assert_eq!(trusted.read("none", LIMIT).unwrap(), None);
}
