use super::*;

const PR_URL: &str = "https://git.example.com/owner/repo/pulls/21";
const ISSUE_URL: &str = "https://git.example.com/owner/repo/issues/4117";

fn item(kind: ItemKind, input: &str) -> SpaceItem {
    SpaceItem {
        kind,
        input: ItemArg::Named(input.parse().unwrap()),
    }
}

#[test]
fn a_number_an_id_and_dash_select_a_space_as_before() {
    for text in ["3", "-", "0b7f5f3e-8a43-4f53-9b0e-55b7c6a2a7f1"] {
        assert_eq!(
            SpaceArg::parse(text).unwrap(),
            SpaceArg::Space(SpaceSelector::parse(text).unwrap())
        );
    }
}

#[test]
fn an_issue_or_pr_url_selects_its_space() {
    assert_eq!(
        SpaceArg::parse(PR_URL).unwrap(),
        SpaceArg::Item(item(ItemKind::Pr, PR_URL))
    );
    assert_eq!(
        SpaceArg::parse(ISSUE_URL).unwrap(),
        SpaceArg::Item(item(ItemKind::Issue, ISSUE_URL))
    );
}

#[test]
fn a_ci_run_url_and_a_name_select_no_space() {
    let run = SpaceArg::parse("https://git.example.com/owner/repo/actions/runs/7").unwrap_err();
    assert!(format!("{run:#}").contains("CI run"), "{run:#}");
    let name = SpaceArg::parse("fix-login").unwrap_err();
    assert!(format!("{name:#}").contains("fix-login"), "{name:#}");
}

fn flags(pr: Option<&str>, issue: Option<&str>) -> ItemSpace {
    ItemSpace {
        pr: pr.map(|input| crate::cli::args::pull_input(input).unwrap()),
        issue: issue.map(|input| input.parse().unwrap()),
    }
}

#[test]
fn the_current_pr_selects_the_same_spaces_with_or_without_the_flag() {
    let current = SpaceArg::parse("pr.").unwrap();
    assert_eq!(flags(Some("pr."), None).or(None).unwrap(), Some(current));
}

#[test]
fn a_flag_stands_in_for_the_space_argument() {
    assert_eq!(
        flags(Some("21"), None).or(None).unwrap(),
        Some(SpaceArg::Item(item(ItemKind::Pr, "21")))
    );
    assert_eq!(
        flags(None, Some("4117")).or(None).unwrap(),
        Some(SpaceArg::Item(item(ItemKind::Issue, "4117")))
    );
    let given = SpaceArg::parse("3").unwrap();
    assert_eq!(
        flags(None, None).or(Some(given.clone())).unwrap(),
        Some(given)
    );
}

#[test]
fn a_flag_beside_the_space_argument_is_refused() {
    let both = flags(Some("21"), None).or(Some(SpaceArg::parse("3").unwrap()));
    let error = both.unwrap_err();
    assert!(format!("{error:#}").contains("--pr"), "{error:#}");
}

#[test]
fn a_flag_adds_its_space_after_the_spaces_given() {
    let given = vec![SpaceArg::parse("3").unwrap()];
    assert_eq!(
        flags(None, Some("4117")).and(given.clone()),
        [
            given[0].clone(),
            SpaceArg::Item(item(ItemKind::Issue, "4117"))
        ]
    );
}

#[test]
fn a_set_of_spaces_selects_its_members() {
    let parsed = SpaceArg::parse("m1/s:-done").unwrap();
    assert!(
        matches!(&parsed, SpaceArg::Set(set) if set.to_string() == "m1/s:-done"),
        "{parsed:?}"
    );
}

#[test]
fn a_set_of_another_kind_is_refused_naming_it() {
    let refused = SpaceArg::parse("m1/pr").unwrap_err().to_string();
    assert!(refused.contains("names PRs"), "{refused}");
}
