use clap::Parser;

use super::*;

/// `shoal branch create`'s arguments, as its subcommand takes them.
#[derive(Parser)]
#[command(allow_missing_positional = true)]
struct Create {
    #[command(flatten)]
    args: BranchCreateArgs,
}

fn create(args: &[&str]) -> anyhow::Result<(Option<SpaceArg>, NewBranch)> {
    let parsed = Create::try_parse_from(["create"].iter().chain(args))?;
    parsed.args.new_branch()
}

#[test]
fn branch_create_takes_a_name_or_the_prs_head() -> anyhow::Result<()> {
    let named = NewBranch::Named("fix".into());
    assert_eq!(create(&["fix"])?, (None, named.clone()));
    assert_eq!(create(&["7", "fix"])?, (Some("7".parse()?), named));
    assert_eq!(create(&["--head"])?, (None, NewBranch::PullHead));
    assert_eq!(
        create(&["--head", "7"])?,
        (Some("7".parse()?), NewBranch::PullHead)
    );
    assert!(create(&["--head", "7", "fix"]).is_err());
    assert!(create(&[]).is_err());
    Ok(())
}

#[derive(Parser)]
struct Delete {
    #[command(flatten)]
    args: BranchDeleteArgs,
}

#[test]
fn branch_delete_requires_names_or_merged_and_reserves_force_for_names() -> anyhow::Result<()> {
    let parse = |args: &[&str]| Delete::try_parse_from(["delete"].iter().chain(args));
    let named = parse(&["one", "two", "--force"])?.args;
    assert_eq!(named.branches, ["one", "two"]);
    assert!(named.force);
    let merged = parse(&["--merged", "--yes", "-r", "repo"])?.args;
    assert!(merged.merged && merged.confirmation.yes);
    assert_eq!(merged.repo.name.as_deref(), Some("repo"));
    assert!(parse(&[]).is_err());
    assert!(parse(&["--force"]).is_err());
    assert!(parse(&["one", "--merged"]).is_err());
    assert!(parse(&["--force", "--merged"]).is_err());
    Ok(())
}

/// `shoal issue edit`'s arguments, as its subcommand takes them.
#[derive(Parser)]
struct IssueEdit {
    #[command(flatten)]
    args: IssueEditArgs,
}

#[test]
fn sub_issue_flags_take_a_bare_number_as_an_issue() -> anyhow::Result<()> {
    for flag in ["--add-sub-issue", "--remove-sub-issue"] {
        let parsed = IssueEdit::try_parse_from(["edit", "i4650", flag, "6099"])?.args;
        let sub_issues = [parsed.add_sub_issue, parsed.remove_sub_issue].concat();
        assert_eq!(sub_issues, [ItemInput::Number(6099)], "{flag}");

        let refusal = IssueEdit::try_parse_from(["edit", flag, "pr6099"])
            .err()
            .map(|error| error.to_string())
            .unwrap_or_default();
        assert!(refusal.contains("i6099"), "{refusal}");
    }
    Ok(())
}
