use clap::Parser;

use crate::cli::{Cli, Command, args::create::CreateCommand, args::create::StartArgs};

fn start(args: &[&str]) -> StartArgs {
    let cli = Cli::try_parse_from(["shoal", "start"].iter().chain(args)).unwrap();
    let Some(Command::Create(CreateCommand::Start(start))) = cli.command else {
        panic!("expected start");
    };
    *start
}

#[test]
fn ci_takes_a_run_or_a_picker_but_no_other_item() {
    let parse = |args: &[&str]| Cli::try_parse_from(["shoal", "start"].iter().chain(args));
    assert!(parse(&["--ci", "https://forge.example/team/app/issues/3"]).is_err());
    assert!(parse(&["--ci", "2765"]).is_ok());
    assert!(parse(&["--ci"]).is_ok());
}

#[test]
fn a_bare_machine_keeps_the_start_on_this_machine() {
    let here = start(&["--machine"]).launch(None);
    assert_eq!((here.machine, here.needs_this_machine), (None, true));
    let desk = start(&["--machine", "desk"]).launch(None);
    assert_eq!(
        (desk.machine, desk.needs_this_machine),
        (Some("desk".into()), false)
    );
    let placed = start(&[]).launch(None);
    assert_eq!((placed.machine, placed.needs_this_machine), (None, false));
}

#[test]
fn a_start_reads_and_writes_the_worktrees_it_names() {
    let launch = start(&[
        "--read", "w12", "--read", "s3", "--read", "4", "--write", "w7",
    ]);
    let launch = launch.launch(None);
    let named = |number| {
        shoal_protocol::model::WorktreeSelector::Number(
            shoal_ids::worktree_ids::WorktreeNumber::new(number),
        )
    };
    assert_eq!(launch.read_worktrees, [named(12)]);
    let spaces: Vec<String> = launch.reads.iter().map(ToString::to_string).collect();
    assert_eq!(spaces, ["s3", "s4"]);
    assert_eq!(launch.write, Some(named(7)));
}

#[test]
fn a_start_that_writes_a_worktree_names_no_new_one() {
    let parse = |flag: &[&str]| {
        Cli::try_parse_from(["shoal", "start", "--write", "w7"].iter().chain(flag)).is_ok()
    };
    assert!(parse(&["--issue", "7"]) && parse(&["--machine", "desk"]));
    for flag in [
        &["--branch", "fix"][..],
        &["--base", "main"],
        &["--in", "3"],
        &["--copy"],
        &["--disposable"],
        &["--repo", "app"],
    ] {
        assert!(!parse(flag), "{flag:?}");
    }
}
