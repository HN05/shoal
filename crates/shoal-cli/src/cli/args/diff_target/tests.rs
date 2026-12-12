use clap::Parser;

use super::*;
use crate::cli::args::{changes::DiffArgs, space_arg::SpaceItem};
use crate::forge::items::link::ItemKind;

#[derive(Parser)]
struct Command {
    #[command(flatten)]
    diff: DiffArgs,
}

fn parsed(args: &[&str]) -> Result<DiffArgs> {
    let command = Command::try_parse_from(std::iter::once("diff").chain(args.iter().copied()))?;
    Ok(command.diff)
}

fn target(text: &str) -> DiffTarget {
    parsed(&[text]).unwrap().target.unwrap()
}

const PULL: &str = "https://forge.example/team/app/pulls/12";
const ISSUE: &str = "https://forge.example/team/app/issues/4";

/// The PR `text` names, as its selector, else its URL.
fn pull(text: &str) -> String {
    let DiffTarget::Pr(Some(item)) = target(text) else {
        panic!("{text} names no PR");
    };
    assert_eq!(item.kind, LinkKind::Pr, "{text}");
    match (item.selector(), item.input) {
        (Some(selector), _) => selector.to_string(),
        (None, ItemInput::Url(url)) => url.to_string(),
        (None, input) => panic!("{text} gave {input:?}"),
    }
}

#[test]
fn a_pr_s_selector_or_url_names_its_diff_and_pr_alone_the_linked_one() {
    assert_eq!(pull("pr12"), "pr12");
    assert_eq!(pull("r2/pr12"), "r2/pr12");
    assert_eq!(pull(PULL), PULL);
    assert_eq!(target("pr"), DiffTarget::Pr(None));
}

#[test]
fn a_space_s_selector_id_or_dash_and_an_issue_url_name_a_space() {
    for text in ["s3", "-", "0b7f5f3e-8a43-4f53-9b0e-55b7c6a2a7f1"] {
        assert_eq!(
            target(text),
            DiffTarget::Space(SpaceArg::parse(text).unwrap()),
            "{text}"
        );
    }
    let issue = SpaceItem {
        kind: ItemKind::Issue,
        input: ISSUE.parse().unwrap(),
    };
    assert_eq!(target(ISSUE), DiffTarget::Space(SpaceArg::Item(issue)));
}

/// The position takes a space and a PR, so a bare number names neither.
#[test]
fn a_bare_number_and_another_kind_are_refused() {
    for text in ["3", "i4", "ci7"] {
        let refused = parsed(&[text]);
        assert!(refused.is_err(), "{text} parsed");
    }
}

#[test]
fn the_pr_flag_is_gone_and_the_issue_flag_selects_a_space() {
    assert!(parsed(&["--pr", "12"]).is_err());
    let diff = parsed(&["--issue", "4"]).unwrap();
    assert_eq!(diff.issue, Some(ItemInput::Number(4)));
    assert!(parsed(&["s3", "--issue", "4"]).is_err());
}

#[test]
fn the_current_space_s_selectors_name_a_space() {
    for current in [".", "s.", ".."] {
        let DiffTarget::Space(SpaceArg::Space(selector)) = target(current) else {
            panic!("{current} names no space");
        };
        assert_eq!(selector.to_string(), current);
    }
    let refused = parsed(&["pr."]).unwrap_err().to_string();
    assert!(refused.contains("say pr"), "{refused}");
}
