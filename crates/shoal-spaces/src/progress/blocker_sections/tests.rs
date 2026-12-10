use std::collections::{BTreeSet, HashMap};

use shoal_ids::space_ids::{SpaceId, SpaceNumber};
use shoal_protocol::progress::{RecordedBlocker, Recording, SectionState};

use super::*;
use crate::progress::issue_blockers::lines::IssueLine;

const REPO: &str = "https://forge.example/team/app";

fn issue(number: u64) -> ItemRef {
    format!("{REPO}/issues/{number}").parse().unwrap()
}

fn blocker(kind: BlockerKind, target: &str, state: SectionState) -> Stored {
    let blocker = RecordedBlocker {
        kind,
        target: target.into(),
        name: if kind == BlockerKind::Space {
            "api <!-- x".into()
        } else {
            target.into()
        },
        reason: "Needs the API".into(),
        lookup_failed: None,
        recorded: Some(Recording::Section {
            issue: issue(42),
            state,
        }),
    };
    Stored {
        item: Stored::item_of(&blocker),
        blocker,
        step: None,
    }
}

fn pr(number: u64) -> String {
    format!("{REPO}/pulls/{number}")
}

fn listed(stored: Stored) -> Listed {
    Listed {
        space: SpaceId::from("blocked"),
        stored,
    }
}

fn numbers() -> HashMap<SpaceId, SpaceNumber> {
    HashMap::from([(SpaceId::from("space-id"), SpaceNumber::new(12))])
}

#[test]
fn the_assigned_issue_lists_each_blocker_once_and_the_blocking_pr_the_issue() {
    let listed = [
        listed(blocker(BlockerKind::Pr, &pr(5), SectionState::Listing)),
        listed(blocker(BlockerKind::Pr, &pr(5), SectionState::Listed)),
        listed(blocker(
            BlockerKind::Space,
            "space-id",
            SectionState::Listing,
        )),
        listed(blocker(
            BlockerKind::CiRun,
            &format!("{REPO}/actions/runs/9"),
            SectionState::Listing,
        )),
    ];
    let shown = sections(&issue(42).identity(), &listed, &[], &numbers());
    let lines: Vec<_> = (shown.blocked_by.iter())
        .map(|line| (line.text.as_str(), line.listed))
        .collect();
    assert_eq!(
        lines,
        [
            (format!("- {}: Needs the API", pr(5)).as_str(), true),
            (
                "- Space s12 (api &lt;!-- x): Needs the API <!-- shoal:space space-id -->",
                false
            ),
            (
                format!("- {REPO}/actions/runs/9: Needs the API").as_str(),
                false
            ),
        ]
    );
    assert!(shown.blocks.is_empty(), "{:?}", shown.blocks);
    let blocking: ItemRef = pr(5).parse().unwrap();
    let shown = sections(&blocking.identity(), &listed, &[], &numbers());
    assert!(shown.blocked_by.is_empty(), "{:?}", shown.blocked_by);
    assert_eq!(shown.blocks, [issue(42).url()]);
}

#[test]
fn a_blocking_item_of_another_repository_lists_nothing() {
    let other = "https://forge.example/team/other/pulls/5";
    let listed = [listed(blocker(
        BlockerKind::Pr,
        other,
        SectionState::Listed,
    ))];
    let blocking: ItemRef = other.parse().unwrap();
    let shown = sections(&blocking.identity(), &listed, &[], &numbers());
    assert_eq!(shown, Sections::default());
}

fn line(target: &str, listed: bool) -> Line {
    Line {
        target: target.into(),
        text: format!("- {target}: Needs it"),
        listed,
    }
}

#[test]
fn a_section_goes_at_the_end_and_leaves_the_rest_of_the_body() {
    let body = "Intro";
    let shown = Sections {
        blocked_by: vec![line(&pr(5), false)],
        blocks: vec![issue(7).url().to_owned()],
    };
    let rewritten = rewritten(body, &shown);
    assert!(
        rewritten
            .body
            .starts_with("Intro\n\n<!-- shoal:blocked-by -->"),
        "{}",
        rewritten.body
    );
    assert!(
        rewritten
            .body
            .ends_with(&format!("- {}\n<!-- /shoal:blocks -->", issue(7).url())),
        "{}",
        rewritten.body
    );
    assert_eq!(rewritten.shown, BTreeSet::from([pr(5)]));
    let emptied = super::rewritten(&rewritten.body, &Sections::default());
    assert_eq!(emptied.body, body);
}

#[test]
fn a_line_someone_deleted_stays_out_until_the_check_lifts_it() {
    let both = Sections {
        blocked_by: vec![line(&pr(5), false), line(&pr(55), false)],
        blocks: Vec::new(),
    };
    let written = rewritten("", &both).body;
    let edited = written.replace(&format!("- {}: Needs it\n", pr(5)), "");
    assert_eq!(
        deleted(&edited, [pr(5).as_str(), pr(55).as_str()]),
        BTreeSet::from([pr(5)])
    );
    let listed = Sections {
        blocked_by: vec![line(&pr(5), true), line(&pr(55), true), line(&pr(6), false)],
        blocks: Vec::new(),
    };
    let again = rewritten(&edited, &listed);
    assert_eq!(again.shown, BTreeSet::from([pr(55), pr(6)]));
    assert!(
        !again.body.contains(&format!("{}:", pr(5))),
        "{}",
        again.body
    );
    // Deleting the whole section deletes every line.
    assert_eq!(
        deleted("Intro", [pr(55).as_str()]),
        BTreeSet::from([pr(55)])
    );
}

#[test]
fn a_changed_reason_queues_the_assigned_issue_and_the_blocking_item() {
    let before = [blocker(BlockerKind::Pr, &pr(5), SectionState::Listing)];
    let mut after = before.clone();
    after[0].blocker.reason = "Needs the fix".into();
    assert_eq!(
        changed_items(&before, &after),
        BTreeSet::from([issue(42).url().to_owned(), pr(5)])
    );
    let mut listed = before.clone();
    listed[0].blocker.recorded = Some(Recording::Section {
        issue: issue(42),
        state: SectionState::Listed,
    });
    assert!(changed_items(&before, &listed).is_empty());
    // Added again, a listed blocker waits for its line anew.
    assert_eq!(
        changed_items(&listed, &before),
        BTreeSet::from([issue(42).url().to_owned(), pr(5)])
    );
}

#[test]
fn a_listed_blocker_that_goes_queues_the_one_its_line_still_waits_for() {
    let waiting = blocker(BlockerKind::Pr, &pr(5), SectionState::Listing);
    let listed = Stored {
        step: Some(crate::progress::blockers::StepRef::Name("Fix".into())),
        ..blocker(BlockerKind::Pr, &pr(5), SectionState::Listed)
    };
    let before = [listed, waiting.clone()];
    assert_eq!(
        changed_items(&before, &[waiting]),
        BTreeSet::from([issue(42).url().to_owned(), pr(5)])
    );
}

#[test]
fn a_deleted_line_lifts_only_a_listed_blocker() {
    let deleted = DeletedLines::from([(issue(42).identity(), pr(5))]);
    let listed = blocker(BlockerKind::Pr, &pr(5), SectionState::Listed);
    let how = listed.deleted_line(&deleted).unwrap();
    assert!(how.contains("body of i42"), "{how}");
    let listing = blocker(BlockerKind::Pr, &pr(5), SectionState::Listing);
    assert_eq!(listing.deleted_line(&deleted), None);
}

#[test]
fn a_section_lists_the_items_its_lines_name_whoever_wrote_them() {
    let body = format!(
        "Intro\n\n{}\n**Blocked by**\n\n- {REPO}/issues/12: Needs the API\n* {REPO}/pulls/13\n\
         - Space s4 (api): Waits <!-- shoal:space x -->\n- {REPO}/issues/12\n\
         - {REPO}/actions/runs/7: Red\n{}",
        BLOCKED_BY.start, BLOCKED_BY.end
    );
    let listed: Vec<String> = listed_items(&body)
        .iter()
        .map(|item| item.url().to_owned())
        .collect();
    assert_eq!(listed, [issue(12).url(), &format!("{REPO}/pulls/13")]);
}

#[test]
fn a_body_without_a_section_lists_nothing() {
    let body = format!("- {REPO}/issues/12");
    assert!(listed_items(&body).is_empty());
}

fn issue_line(blocker: &str, listed: bool) -> IssueLine {
    IssueLine {
        issue: issue(42),
        blocker: blocker.parse().unwrap(),
        listed,
    }
}

#[test]
fn an_issue_s_own_line_names_only_its_blocker() {
    let lines = [issue_line(&pr(13), true)];
    let shown = sections(&issue(42).identity(), &[], &lines, &numbers());
    let texts: Vec<_> = (shown.blocked_by.iter())
        .map(|line| (line.text.as_str(), line.listed))
        .collect();
    assert_eq!(texts, [(format!("- {}", pr(13)).as_str(), true)]);
}

#[test]
fn a_blocking_item_of_the_issue_s_repository_shows_the_issue_its_line_blocks() {
    let lines = [issue_line(&pr(13), false)];
    let blocking: ItemRef = pr(13).parse().unwrap();
    let shown = sections(&blocking.identity(), &[], &lines, &numbers());
    assert_eq!(shown.blocks, [issue(42).url()]);
}

#[test]
fn a_space_s_line_and_the_issue_s_own_share_one_line() {
    let listed = [listed(blocker(
        BlockerKind::Pr,
        &pr(13),
        SectionState::Listed,
    ))];
    let lines = [issue_line(&pr(13), false)];
    let shown = sections(&issue(42).identity(), &listed, &lines, &numbers());
    let texts: Vec<_> = (shown.blocked_by.iter())
        .map(|line| line.text.as_str())
        .collect();
    assert_eq!(texts.len(), 1, "{texts:?}");
    assert!(texts[0].contains("Needs the API"), "{}", texts[0]);
}

fn section(lines: &[String]) -> String {
    let lines = lines.join("\n");
    format!(
        "Intro\n\n{}\n**Blocked by**\n\n{lines}\n{}",
        BLOCKED_BY.start, BLOCKED_BY.end
    )
}

#[test]
fn removing_a_line_keeps_the_section_s_other_lines() {
    let kept = format!("- {}: Needs the API", pr(5));
    let body = section(&[format!("- {}", pr(13)), kept.clone()]);
    let removed = without_line(&body, &pr(13)).unwrap();
    assert_eq!(removed, section(&[kept]));
}

#[test]
fn removing_the_last_line_removes_the_section() {
    let body = section(&[format!("* {}: by hand", pr(13))]);
    assert_eq!(without_line(&body, &pr(13)).as_deref(), Some("Intro"));
}

#[test]
fn removing_a_line_the_section_lacks_changes_nothing() {
    let body = section(&[format!("- {}5", pr(13))]);
    assert_eq!(without_line(&body, &pr(13)), None);
    assert_eq!(without_line("Intro", &pr(13)), None);
}
