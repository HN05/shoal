use clap::Parser as _;

use super::*;
use crate::cli::{Cli, Command, args::resources::ResourcesCommand};

fn args(line: &str) -> AcquireArgs {
    let cli = Cli::try_parse_from(line.split(' ')).unwrap();
    let Some(Command::Resources(ResourcesCommand::Acquire(args))) = cli.command else {
        panic!("{line} acquires nothing");
    };
    *args
}

#[test]
fn a_thread_hold_takes_no_space_and_no_option_of_a_lease() {
    let checked = |line: &str| ensure_only_a_thread(&args(line)).map_err(|error| error.to_string());
    assert_eq!(checked("shoal acquire s3/t2 --reason later"), Ok(()));
    let queued = checked("shoal acquire s3/t2 --queue").unwrap_err();
    assert_eq!(queued, "--queue does not fit a hold on a thread");
    for line in [
        "shoal acquire s3/t2 --space s3",
        "shoal acquire s3/t2 --pr 42",
    ] {
        let refused = checked(line).unwrap_err();
        assert!(refused.contains("as s3/t2 does"), "{line}: {refused}");
    }
}
