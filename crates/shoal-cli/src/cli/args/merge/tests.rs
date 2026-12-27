use clap::Parser;

use super::*;

#[derive(Parser)]
struct Command {
    #[command(flatten)]
    merge: MergeArgs,
}

fn parsed(args: &[&str]) -> Result<MergeArgs> {
    let command = Command::try_parse_from(std::iter::once("merge").chain(args.iter().copied()))?;
    Ok(command.merge)
}

fn merged(args: &[&str]) -> Result<Merged> {
    parsed(args)?.merged()
}

const PULL: &str = "https://forge.example/team/app/pulls/12";

#[test]
fn without_an_item_the_space_s_work_merges() -> Result<()> {
    assert_eq!(merged(&[])?, Merged::Work);
    assert_eq!(merged(&["-s", "3"])?, Merged::Work);
    // A repository names where a PR number is, so it needs one.
    assert!(merged(&["--repo", "team/app"]).is_err());
    Ok(())
}

#[test]
fn a_number_a_url_or_pr_names_a_pr() -> Result<()> {
    assert_eq!(merged(&["12"])?, Merged::Pr(Some(ItemInput::Number(12))));
    assert_eq!(merged(&["pr12"])?, Merged::Pr(Some(ItemInput::Number(12))));
    assert_eq!(merged(&["pr"])?, Merged::Pr(None));
    assert_eq!(merged(&["pr."])?, Merged::CurrentPr);
    let Merged::Pr(Some(ItemInput::Url(url))) = merged(&[PULL])? else {
        panic!("{PULL} names no PR");
    };
    assert_eq!(url.to_string(), PULL);
    assert_eq!(
        merged(&["12", "--repo", "team/other"])?,
        Merged::Pr(Some(ItemInput::Number(12)))
    );
    Ok(())
}

#[test]
fn only_prs_merge() {
    for args in [
        &["i4"][..],
        &["ci2765"],
        &["review"],
        &["pr", "12"],
        &["https://forge.example/team/app/issues/4"],
        &["https://forge.example/team/app/actions/runs/2765"],
    ] {
        assert!(merged(args).is_err(), "{args:?} merged");
    }
}

#[test]
fn a_merge_refuses_the_flags_of_the_path_it_does_not_take() -> Result<()> {
    assert!(parsed(&["--push"])?.ensure_pull_flags("pr12").is_err());
    assert!(parsed(&["--no-push"])?.ensure_pull_flags("pr12").is_err());
    assert!(
        parsed(&["-X", "squash", "--auto"])?
            .ensure_pull_flags("pr12")
            .is_ok()
    );
    for flags in [&["--delete-branch"][..], &["--auto"], &["--cancel-auto"]] {
        let args = parsed(flags)?;
        assert!(args.ensure_local_flags("space 3").is_err(), "{flags:?}");
    }
    assert!(
        parsed(&["--push", "--yes"])?
            .ensure_local_flags("space 3")
            .is_ok()
    );
    Ok(())
}

#[test]
fn a_local_merge_takes_every_method_and_a_message() -> Result<()> {
    for flags in [
        &["-X", "merge"][..],
        &["-X", "squash", "--message", "Fix login"],
        &["-X", "rebase"],
    ] {
        assert!(
            parsed(flags)?.ensure_local_flags("space 3").is_ok(),
            "{flags:?}"
        );
    }
    Ok(())
}

#[test]
fn push_flags_override_the_configured_push() -> Result<()> {
    assert_eq!(parsed(&[])?.push(), None);
    assert_eq!(parsed(&["--push"])?.push(), Some(true));
    assert_eq!(parsed(&["--push", "--no-push"])?.push(), Some(false));
    Ok(())
}

#[test]
fn flags_of_both_paths_are_refused_before_a_space_is_chosen() -> Result<()> {
    for flags in [&["--auto", "--push"][..], &["--delete-branch", "--no-push"]] {
        assert!(merged(flags).is_err(), "{flags:?}");
    }
    assert_eq!(merged(&["-X", "squash", "--push"])?, Merged::Work);
    // A message for a method that does not squash is refused too.
    for method in ["merge", "rebase"] {
        assert!(
            merged(&["-X", method, "--message", "Fix"]).is_err(),
            "{method}"
        );
    }
    assert_eq!(merged(&["-X", "squash", "--message", "Fix"])?, Merged::Work);
    assert_eq!(merged(&["--message", "Fix"])?, Merged::Work);
    for empty in ["", "  \n"] {
        assert!(merged(&["--message", empty]).is_err(), "{empty:?}");
    }
    Ok(())
}

#[test]
fn into_merges_a_worktree_by_its_selector_or_bare_number() -> Result<()> {
    let into = |worktree: Option<&str>| -> Result<Merged> {
        Ok(Merged::Worktree {
            worktree: worktree.map(str::parse).transpose()?,
            into: "w3".parse()?,
        })
    };
    assert_eq!(merged(&["w12", "--into", "w3"])?, into(Some("w12"))?);
    assert_eq!(merged(&["12", "--into", "3"])?, into(Some("w12"))?);
    assert_eq!(merged(&["--into", "w3"])?, into(None)?);
    assert!(merged(&["w12", "--into", "w3", "-X", "squash", "--message", "Fix"]).is_ok());
    Ok(())
}

#[test]
fn a_worktree_and_into_need_each_other() {
    for args in [
        &["w12"][..],
        &["pr", "--into", "w3"],
        &[PULL, "--into", "w3"],
        &["r2/pr12", "--into", "w3"],
    ] {
        assert!(merged(args).is_err(), "{args:?} merged");
    }
}

#[test]
fn into_refuses_the_flags_of_the_other_merges() {
    for flags in [
        &["-s", "3"][..],
        &["--push"],
        &["--no-push"],
        &["--auto"],
        &["--delete-branch"],
        &["--repo", "team/app"],
    ] {
        let args = [&["w12", "--into", "w3"][..], flags].concat();
        assert!(parsed(&args).is_err(), "{flags:?} parsed");
    }
}
