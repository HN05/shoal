use super::*;
use crate::sessions::zmx::parse_list;

#[test]
fn only_a_session_marked_for_this_state_directory_names_its_waiting_shell() {
    let marked = awaiting_label("abc", 42);
    let other = awaiting_label("def", 43);
    let sessions = parse_list(&format!(
        "  name=marked\tpid=7\tcreated=100\t{marked}\n\
         \x20 name=other\tpid=8\tcreated=100\t{other}\n\
         \x20 name=cleared\tpid=9\tcreated=100\tshoal.rerun=\n\
         \x20 name=bare\tpid=10\tcreated=100\n",
    ));
    let waiting: Vec<(&str, u32)> = (sessions.iter())
        .filter_map(|(name, fields)| Some((name.as_str(), waiting_shell(fields, "abc")?)))
        .collect();
    assert_eq!(waiting, [("marked", 42)]);
}

#[test]
fn the_mark_names_its_shell_in_what_zmx_takes_for_a_label_value() {
    let digest = state_digest(std::path::Path::new("/")).unwrap();
    let label = awaiting_label(&digest, u32::MAX);
    let (_, value) = label.split_once('=').unwrap();
    let refused = |c: char| !(c.is_ascii_alphanumeric() || "-_.".contains(c));
    assert!(!value.contains(refused), "{label}");
}

#[test]
fn only_the_login_shell_the_wrapper_left_waits_for_the_rerun() {
    let words = |words: &[&str]| words.iter().map(OsString::from).collect::<Vec<_>>();
    assert!(is_login_shell(&words(&["/bin/zsh", "-l"])));
    assert!(!is_login_shell(&words(&["cat"])));
    assert!(!is_login_shell(&words(&["vim", "-l"])));
    assert!(!is_login_shell(&words(&[
        "/bin/sh",
        "-c",
        "exec \"$SHELL\" -l"
    ])));
    assert!(!is_login_shell(&words(&["shoal", "internal", "session"])));
}
