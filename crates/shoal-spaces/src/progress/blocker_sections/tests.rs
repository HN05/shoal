use std::collections::BTreeSet;

use super::*;
use crate::progress::issue_blockers::lines::IssueLine;

const REPO: &str = "https://forge.example/team/app";

fn issue(number: u64) -> ItemRef {
    format!("{REPO}/issues/{number}").parse().unwrap()
}

fn pr(number: u64) -> String {
    format!("{REPO}/pulls/{number}")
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
    let shown = sections(&issue(42).identity(), &lines);
    let texts: Vec<_> = (shown.blocked_by.iter())
        .map(|line| (line.text.as_str(), line.listed))
        .collect();
    assert_eq!(texts, [(format!("- {}", pr(13)).as_str(), true)]);
}

#[test]
fn a_target_two_lines_name_shows_once_and_listed_if_either_was() {
    let lines = [issue_line(&pr(13), false), issue_line(&pr(13), true)];
    let shown = sections(&issue(42).identity(), &lines);
    assert_eq!(shown.blocked_by, [line_of(&pr(13), true)]);
}

fn line_of(target: &str, listed: bool) -> Line {
    Line {
        target: target.into(),
        text: format!("- {target}"),
        listed,
    }
}

#[test]
fn a_blocking_item_of_another_repository_shows_nothing() {
    let other = "https://forge.example/team/other/pulls/5";
    let lines = [issue_line(other, true)];
    let blocking: ItemRef = other.parse().unwrap();
    assert_eq!(sections(&blocking.identity(), &lines), Sections::default());
}

#[test]
fn a_blocking_item_of_the_issue_s_repository_shows_the_issue_its_line_blocks() {
    let lines = [issue_line(&pr(13), false)];
    let blocking: ItemRef = pr(13).parse().unwrap();
    let shown = sections(&blocking.identity(), &lines);
    assert_eq!(shown.blocks, [issue(42).url()]);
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

#[test]
fn a_rewrite_keeps_only_the_issue_s_own_lines() {
    let space_line = "- Space s4 (api): Waits <!-- shoal:space x -->";
    let body = section(&[space_line.to_owned(), format!("- {}", pr(13))]);
    let own = Sections {
        blocked_by: vec![line_of(&pr(13), true)],
        blocks: Vec::new(),
    };
    let rewritten = rewritten(&body, &own).body;
    let own_line = format!("- {}\n", pr(13));
    assert!(
        rewritten.contains(&own_line) && !rewritten.contains("shoal:space"),
        "{rewritten}"
    );
    let emptied = super::rewritten(&body, &Sections::default());
    assert_eq!(emptied.body, "Intro");
}
