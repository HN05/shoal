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

#[test]
fn the_users_attributes_file_is_found_as_git_finds_it() {
    let found = |variables: &[(&str, &str)]| {
        super::user_attributes_in(&super::Environment::from_iter(variables.iter().copied()))
    };
    let path = |path: &str| Some(std::path::PathBuf::from(path));
    assert_eq!(found(&[]), None);
    assert_eq!(
        found(&[("HOME", "/home")]),
        path("/home/.config/git/attributes")
    );
    let empty = [("HOME", "/home"), ("XDG_CONFIG_HOME", "")];
    assert_eq!(found(&empty), path("/home/.config/git/attributes"));
    let set = [("HOME", "/home"), ("XDG_CONFIG_HOME", "/xdg")];
    assert_eq!(found(&set), path("/xdg/git/attributes"));
}
