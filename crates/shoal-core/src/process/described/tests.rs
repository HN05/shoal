use std::{
    io::{BufRead as _, BufReader},
    process::{Command, Stdio},
};

use super::*;

/// The script of a shell that says when it runs, then waits on its input.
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
fn control_characters_show_as_question_marks() {
    let arguments = ["sh".into(), "-c".into(), "echo a\nb\x1b[2J\t".into()];
    assert_eq!(printable(&command_line(&arguments)), "sh -c echo a?b?[2J?");
}
