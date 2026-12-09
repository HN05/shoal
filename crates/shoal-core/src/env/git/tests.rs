#[test]
fn the_system_config_of_another_git_is_asked_of_that_git() {
    let root = tempfile::tempdir().unwrap();
    let bin = root.path().join("bin");
    std::fs::create_dir(&bin).unwrap();
    let git = bin.join("git");
    let script = "#!/bin/sh\ncase \"$*\" in\n*'var GIT_CONFIG_SYSTEM') echo /other/gitconfig;;\n*) exit 1;;\nesac\n";
    std::fs::write(&git, script).unwrap();
    let executable = std::os::unix::fs::PermissionsExt::from_mode(0o755);
    std::fs::set_permissions(&git, executable).unwrap();

    assert_eq!(
        super::system_config_of_git_on(bin.as_os_str()),
        Some(std::path::PathBuf::from("/other/gitconfig"))
    );
    let path = std::env::var_os("PATH").unwrap();
    assert_eq!(
        super::system_config_of_git_on(&path).as_deref(),
        super::system_config()
    );
}
