use super::*;
use crate::sessions::zmx::parse_list;

#[test]
fn only_a_session_marked_for_this_state_directory_names_its_waiting_shell() {
    let sessions = parse_list(
        "  name=marked\tpid=7\tcreated=100\tshoal.rerun=abc:42\n\
         \x20 name=other\tpid=8\tcreated=100\tshoal.rerun=def:43\n\
         \x20 name=cleared\tpid=9\tcreated=100\tshoal.rerun=\n\
         \x20 name=bare\tpid=10\tcreated=100\n",
    );
    let waiting: Vec<(&str, u32)> = (sessions.iter())
        .filter_map(|(name, fields)| Some((name.as_str(), waiting_shell(fields, "abc")?)))
        .collect();
    assert_eq!(waiting, [("marked", 42)]);
}

#[test]
fn only_the_login_shell_the_wrapper_left_waits_for_the_rerun() {
    let words = |words: &[&str]| words.iter().map(OsString::from).collect::<Vec<_>>();
    assert!(is_login_shell(&words(&["/bin/zsh", "-l"])));
    // The user replaced the shell, or the wrapper has not become it yet.
    assert!(!is_login_shell(&words(&["cat"])));
    assert!(!is_login_shell(&words(&["vim", "-l"])));
    assert!(!is_login_shell(&words(&[
        "/bin/sh",
        "-c",
        "exec \"$SHELL\" -l"
    ])));
    assert!(!is_login_shell(&words(&["shoal", "internal", "session"])));
}
