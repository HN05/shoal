use super::*;

#[test]
fn xdg_config_home_belongs_to_the_home_home_names() {
    let env = Environment::from_iter([("HOME", "/home/user"), ("XDG_CONFIG_HOME", "/config")]);
    assert_eq!(
        config_home(&env, Path::new("/home/user")),
        Path::new("/config")
    );
    // Another home, such as a test's temporary one, keeps its config inside.
    assert_eq!(
        config_home(&env, Path::new("/tmp/home")),
        Path::new("/tmp/home/.config")
    );
    let relative = env.with([("XDG_CONFIG_HOME", "config")]);
    assert_eq!(
        config_home(&relative, Path::new("/home/user")),
        Path::new("/home/user/.config")
    );
}
