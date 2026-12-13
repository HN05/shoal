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
