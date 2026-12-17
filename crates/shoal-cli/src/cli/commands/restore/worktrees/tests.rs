use super::*;

#[test]
fn restore_targets_take_w_numbers_as_worktrees() {
    let targets =
        ["s3", "w12", "w"].map(|text| RestoreTarget::parse(text).map_err(|e| e.to_string()));

    assert_eq!(
        targets[1],
        Ok(RestoreTarget::Worktree(WorktreeNumber::new(12)))
    );
    assert!(
        matches!(targets[0], Ok(RestoreTarget::Space(_))),
        "{targets:?}"
    );
    assert!(targets[2].is_err(), "{targets:?}");
}

#[test]
fn split_keeps_spaces_apart_from_worktrees() {
    let targets = ["w12", "s3", "w4"].map(|text| RestoreTarget::parse(text).unwrap());

    let (spaces, worktrees) = split(targets.into());

    assert_eq!(spaces.len(), 1);
    assert_eq!(worktrees, [WorktreeNumber::new(12), WorktreeNumber::new(4)]);
}

fn restore_args(args: &[&str]) -> RestoreArgs {
    use clap::Parser;

    let cli = crate::cli::Cli::try_parse_from([&["shoal", "restore"][..], args].concat()).unwrap();
    match cli.command {
        Some(crate::cli::Command::Sessions(
            crate::cli::args::sessions::SessionsCommand::Restore(args),
        )) => args,
        command => panic!("{command:?}"),
    }
}

#[test]
fn a_removed_worktree_restores_only_alone() {
    let alone = restore_args(&["w12"]);
    let (spaces, worktrees) = split(alone.space.clone());
    ensure_alone(&alone, &spaces, &worktrees).unwrap();

    let with_space = restore_args(&["w12", "s3"]);
    let (spaces, worktrees) = split(with_space.space.clone());
    let error = (ensure_alone(&with_space, &spaces, &worktrees).unwrap_err()).to_string();
    assert!(error.contains("apart from spaces"), "{error}");

    for option in ["--no-resume", "--focus"] {
        let with_option = restore_args(&["w4", "w12", option]);
        let (spaces, worktrees) = split(with_option.space.clone());
        let error = (ensure_alone(&with_option, &spaces, &worktrees).unwrap_err()).to_string();
        assert!(error.contains("run shoal restore w4 w12 alone"), "{error}");
    }
}
