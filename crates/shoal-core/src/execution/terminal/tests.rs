use super::*;
use crate::test_support::printed;

#[tokio::test]
async fn a_command_takes_the_terminal_as_it_starts() {
    let root = tempfile::tempdir_in("/tmp").unwrap();
    let output = crate::test_support::in_new_terminal(
        root.path(),
        "execution::terminal::tests::foreground_child",
    )
    .await;
    assert!(output.status.success(), "{}", printed(&output));
}

/// A terminal takes escape sequences only when its `TERM` names one that
/// is not `dumb`.
#[tokio::test]
async fn only_a_terminal_term_names_takes_escape_sequences() {
    let root = tempfile::tempdir_in("/tmp").unwrap();
    let output = crate::test_support::in_new_terminal(
        root.path(),
        "execution::terminal::tests::escapes_taken",
    )
    .await;
    assert!(output.status.success(), "{}", printed(&output));
}

#[tokio::test]
#[ignore = "isolated terminal owner launched by the escape sequence test"]
async fn escapes_taken() {
    if std::env::var_os("SHOAL_TEST_HELPER").is_none() {
        return;
    }
    for (term, takes) in [
        (Some("xterm-256color"), true),
        (Some("dumb"), false),
        (Some(""), false),
        (None, false),
    ] {
        let env: crate::env::Environment = term.map(|term| ("TERM", term)).into_iter().collect();
        let terminal = Terminal::capture(true, &env).unwrap().unwrap();
        assert_eq!(terminal.takes_escapes(), takes, "TERM={term:?}");
    }
}

#[tokio::test]
#[ignore = "isolated terminal owner launched by handoff regression"]
async fn foreground_child() {
    if std::env::var_os("SHOAL_TEST_HELPER").is_none() {
        return;
    }
    let terminal = Terminal::capture(true, &crate::env::Environment::inherited())
        .unwrap()
        .unwrap();
    let mut command = Command::new("perl");
    command.args([
        "-MPOSIX",
        "-e",
        "exit(POSIX::tcgetpgrp(0) == getpgrp() ? 0 : 3)",
    ]);
    terminal.hand_over_at_start(&mut command);
    // Nothing gives the command the terminal but its own start.
    let status = command
        .process_group(0)
        .spawn()
        .unwrap()
        .wait()
        .await
        .unwrap();
    drop(terminal);
    assert_eq!(status.code(), Some(0));
}
