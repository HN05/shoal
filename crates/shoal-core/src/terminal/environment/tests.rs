use std::collections::BTreeMap;

use super::*;

#[test]
fn a_start_unsets_on_its_worker_the_variables_its_terminal_leaves_unset() {
    let mut command = std::process::Command::new("true");
    let env = BTreeMap::from([
        ("TMUX_TMPDIR".to_owned(), String::new()),
        ("HERDR_SESSION".to_owned(), "work".to_owned()),
    ]);
    apply_start_environment(&mut command, &env);
    let applied: BTreeMap<_, _> = (command.get_envs())
        .map(|(name, value)| (name.to_owned(), value.map(ToOwned::to_owned)))
        .collect();
    assert_eq!(applied[std::ffi::OsStr::new("TMUX_TMPDIR")], None);
    assert_eq!(
        applied[std::ffi::OsStr::new("HERDR_SESSION")],
        Some("work".into())
    );
}

#[test]
fn a_queued_start_keeps_every_server_variable_set_or_not() {
    let selection: BTreeMap<_, _> =
        server_selection(|name| (name == "HERDR_SESSION").then(|| "work".to_owned())).collect();
    assert_eq!(selection["HERDR_SESSION"], "work");
    // The daemon's socket must not stand in for the session the caller chose.
    assert_eq!(selection["HERDR_SOCKET_PATH"], "");
    assert_eq!(selection["REX_SERVER"], "");
    assert_eq!(selection["TMUX"], "");
    assert_eq!(selection["TMUX_TMPDIR"], "");
    assert_eq!(selection["ZELLIJ_SOCKET_DIR"], "");
}
