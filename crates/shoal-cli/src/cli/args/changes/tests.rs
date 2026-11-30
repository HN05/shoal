use clap::Parser;

use super::*;

/// `shoal branch create`'s arguments, as its subcommand takes them.
#[derive(Parser)]
#[command(allow_missing_positional = true)]
struct Create {
    #[command(flatten)]
    args: BranchCreateArgs,
}

fn create(args: &[&str]) -> anyhow::Result<(Option<SpaceSelector>, NewBranch)> {
    let parsed = Create::try_parse_from(["create"].iter().chain(args))?;
    parsed.args.new_branch()
}

#[test]
fn branch_create_takes_a_name_or_the_prs_head() -> anyhow::Result<()> {
    let named = NewBranch::Named("fix".into());
    assert_eq!(create(&["fix"])?, (None, named.clone()));
    assert_eq!(create(&["7", "fix"])?, (Some("7".parse()?), named));
    assert_eq!(create(&["--head"])?, (None, NewBranch::PullHead));
    // With --head, a lone argument names the workspace.
    assert_eq!(
        create(&["--head", "7"])?,
        (Some("7".parse()?), NewBranch::PullHead)
    );
    assert!(create(&["--head", "7", "fix"]).is_err());
    assert!(create(&[]).is_err());
    Ok(())
}
