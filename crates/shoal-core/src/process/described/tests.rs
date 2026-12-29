use std::{
    io::{BufRead as _, BufReader},
    process::{Command, Stdio},
};

use super::*;

const WAITING: &str = "echo running; read line";

#[test]
fn running_processes_are_described_and_exited_ones_left_out() {
    let mut child = Command::new("sh")
        .args(["-c", WAITING])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let running = child.id();
    // `spawn` can return before the kernel shows the new program's command
    // line, but the shell reads its script only after that.
    let mut said = String::new();
    BufReader::new(child.stdout.take().unwrap())
        .read_line(&mut said)
        .unwrap();
    let mut exited = Command::new("true").spawn().unwrap();
    let gone = exited.id();
    exited.wait().unwrap();

    let described = describe(&[std::process::id(), running, gone]);
    child.kill().unwrap();
    child.wait().unwrap();
    let described = described.unwrap();

    assert_eq!(described[&running].command, format!("sh -c {WAITING}"));
    assert!(described[&std::process::id()].elapsed >= described[&running].elapsed);
    assert!(!described.contains_key(&gone));
}

#[test]
fn a_running_process_program_is_the_file_it_runs() {
    let own = std::env::current_exe().unwrap().canonicalize().unwrap();
    assert_eq!(
        program(std::process::id()).as_deref(),
        Some(&*own.to_string_lossy())
    );

    let mut exited = Command::new("true").spawn().unwrap();
    let gone = exited.id();
    exited.wait().unwrap();
    assert_eq!(program(gone), None);
}

#[test]
fn a_program_whose_file_is_hidden_shows_its_name() {
    let named = |name: &str| Some(name.to_owned());
    assert_eq!(
        program_shown(Some("/usr/bin/pkill".into()), || named("pkill")),
        named("/usr/bin/pkill")
    );
    assert_eq!(program_shown(None, || named("systemd")), named("systemd"));
    assert_eq!(program_shown(None, || named("a\nb\x1b")), named("a?b?"));
    assert_eq!(program_shown(None, || None), None);
}

#[test]
fn control_characters_show_as_question_marks() {
    let arguments = ["sh".into(), "-c".into(), "echo a\nb\x1b[2J\t".into()];
    assert_eq!(printable(&command_line(&arguments)), "sh -c echo a?b?[2J?");
}
