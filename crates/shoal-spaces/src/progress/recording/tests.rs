use shoal_forge_types::items::reference::{ItemInput, ItemRef};
use shoal_protocol::progress::{DependencyState, Recording, SectionState, ShoalOnly};

use super::*;

const ISSUES: &str = "https://forge.example/team/app/issues";

fn assigned(number: u64) -> ItemRef {
    format!("{ISSUES}/{number}").parse().unwrap()
}

fn written_on(number: u64) -> Option<Recording> {
    Some(Recording::Dependency {
        issue: assigned(number),
        state: DependencyState::Writing,
    })
}

#[test]
fn an_issue_or_pr_blocker_goes_on_the_one_assigned_issue() {
    for kind in [BlockerKind::Issue, BlockerKind::Pr] {
        let recorded = recording(kind, None, true, &[assigned(42)], None).unwrap();
        assert_eq!(recorded, written_on(42));
    }
}

#[test]
fn a_space_or_ci_run_blocker_goes_in_the_assigned_issues_body() {
    let listing = Some(Recording::Section {
        issue: assigned(42),
        state: SectionState::Listing,
    });
    for kind in [BlockerKind::Space, BlockerKind::CiRun] {
        let recorded = recording(kind, None, true, &[assigned(42)], None).unwrap();
        assert_eq!(recorded, listing);
    }
    let launch = recording(BlockerKind::Launch, None, true, &[assigned(42)], None);
    assert_eq!(launch.unwrap(), None);
}

#[test]
fn a_blocker_stays_in_shoal_without_the_setting_or_an_assigned_issue() {
    let shoal_only = |reason| Some(Recording::ShoalOnly { reason });
    assert_eq!(
        recording(BlockerKind::Issue, None, false, &[assigned(42)], None).unwrap(),
        shoal_only(ShoalOnly::Setting)
    );
    assert_eq!(
        recording(BlockerKind::Space, None, true, &[], None).unwrap(),
        shoal_only(ShoalOnly::Unassigned)
    );
}

#[test]
fn several_assigned_issues_need_the_one_the_blocker_holds_back() {
    let issues = [assigned(42), assigned(43)];
    let refused = recording(BlockerKind::CiRun, None, true, &issues, None).unwrap_err();
    let refused = format!("{refused:#}");
    assert!(
        refused.contains("--issue") && refused.contains("i42, i43"),
        "{refused}"
    );
    let chosen =
        |input: ItemInput| recording(BlockerKind::Issue, None, true, &issues, Some(&input));
    assert_eq!(chosen(ItemInput::Number(43)).unwrap(), written_on(43));
    assert_eq!(
        chosen(ItemInput::Url(assigned(43))).unwrap(),
        written_on(43)
    );
    let other = format!("{:#}", chosen(ItemInput::Number(7)).unwrap_err());
    assert!(other.contains("--issue 7"), "{other}");
}

#[test]
fn a_blocker_that_is_the_issue_it_holds_back_stays_in_shoal() {
    let own = Some(Recording::ShoalOnly {
        reason: ShoalOnly::OwnIssue,
    });
    let blocker = assigned(42);
    let recorded = recording(
        BlockerKind::Issue,
        Some(&blocker),
        true,
        &[assigned(42)],
        None,
    );
    assert_eq!(recorded.unwrap(), own);
    // Forgejo numbers PRs with issues, so its PR route reaches the same item.
    let pr: ItemRef = "https://forge.example/Team/App/pulls/42".parse().unwrap();
    let recorded = recording(BlockerKind::Pr, Some(&pr), true, &[assigned(42)], None);
    assert_eq!(recorded.unwrap(), own);
    let issues = [assigned(42), assigned(43)];
    let chosen = ItemInput::Number(43);
    let recorded = recording(
        BlockerKind::Issue,
        Some(&blocker),
        true,
        &issues,
        Some(&chosen),
    );
    assert_eq!(recorded.unwrap(), written_on(43));
}
