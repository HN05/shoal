use super::*;
use crate::forge::{
    activity::{
        status::CheckResult,
        view::{Comment, IssueDependencies, ReviewComment, SubmittedReviewState},
    },
    ci::{checks::CheckLog, job_failure::JobFailure},
    items::{item::ItemState, link::ItemKind},
    numbers::CommentId,
};
use shoal_refs::CommitId;

const ISSUE: &str = "https://forge.example/team/app/issues/34";
const PR: &str = "https://forge.example/team/app/pulls/35";

fn details(number: u64, title: &str) -> Details {
    Details {
        number,
        title: title.into(),
        state: ItemState::Open,
        author: "ada".into(),
        created_at: "2026-12-01T09:00:00Z".into(),
        labels: vec!["type/bug".into(), "area/cli".into()],
        assignees: Vec::new(),
        milestone: None,
        body: "First line.\n\nSecond paragraph.".into(),
        pr: None,
        comments: Some(Vec::new()),
        reviews: None,
        reactions: Vec::new(),
        dependencies: None,
    }
}

fn view(url: &str, kind: ItemKind, details: Details) -> ItemView {
    ItemView {
        url: url.parse().unwrap(),
        kind,
        details: Some(details),
        check_logs: Vec::new(),
        errors: Vec::new(),
    }
}

fn comment(id: u64, author: &str, body: &str) -> Comment {
    Comment {
        id: CommentId::new(id),
        post: None,
        author: author.into(),
        created_at: format!("2026-12-0{id}T10:00:00Z"),
        body: body.into(),
        reactions: vec![reaction("+1", 1, false)],
    }
}

fn reaction(content: &str, count: u64, reacted: bool) -> Reaction {
    Reaction {
        content: content.into(),
        count,
        reacted,
    }
}

fn plain(view: &ItemView) -> String {
    let shown = Shown {
        notes: &[],
        reactions: Reactions::Hidden,
    };
    item(view, &shown, &Plain)
}

#[test]
fn an_issue_states_its_header_and_whole_body() {
    let text = plain(&view(ISSUE, ItemKind::Issue, details(34, "Crash on start")));
    assert!(
        text.starts_with(&format!("i34: Crash on start\nURL:      {ISSUE}\n")),
        "{text}"
    );
    assert!(text.contains("State:    open\n"), "{text}");
    assert!(text.contains("Author:   ada\n"), "{text}");
    assert!(text.contains("Labels:   type/bug, area/cli\n"), "{text}");
    assert!(
        text.contains("  First line.\n\n  Second paragraph.\n"),
        "{text}"
    );
}

#[test]
fn an_item_without_comments_says_it_has_none() {
    let text = plain(&view(ISSUE, ItemKind::Issue, details(34, "Crash")));
    assert!(text.contains("Comments: 0\n"), "{text}");
}

#[test]
fn comments_follow_oldest_first_with_author_time_and_whole_body() {
    let mut issue = details(34, "Crash");
    let long = "word ".repeat(400);
    issue.comments = Some(vec![
        comment(1, "ada", "It fails on Linux."),
        comment(2, "grace", long.trim()),
    ]);
    let text = plain(&view(ISSUE, ItemKind::Issue, issue));
    let first = text.find("  ada · 2026-12-01T10:00:00Z · comment 1\n");
    let second = text.find("  grace · 2026-12-02T10:00:00Z · comment 2\n");
    assert!(first.is_some_and(|first| second > Some(first)), "{text}");
    assert!(text.contains("Comments: 2\n"), "{text}");
    assert!(text.contains("    It fails on Linux.\n"), "{text}");
    assert!(text.contains(&format!("    {}\n", long.trim())), "{text}");
}

#[test]
fn numbered_comments_name_their_posts() {
    let mut pull = pull();
    pull.comments = Some(vec![comment(1, "ada", "Looks right.")]);
    pull.reviews = Some(vec![Review {
        author: "grace".into(),
        state: SubmittedReviewState::Commented,
        submitted_at: "2026-12-03T10:00:00Z".into(),
        commit: None,
        body: String::new(),
        comments: [(7, "2026-12-03T09:00:00Z"), (8, "2026-12-03T09:30:00Z")]
            .map(|(id, created_at)| ReviewComment {
                id: CommentId::new(id),
                post: None,
                thread: CommentId::new(7),
                author: "grace".into(),
                created_at: created_at.into(),
                path: "src/main.rs".into(),
                line: Some(42),
                body: format!("Comment {id}."),
                resolved: None,
                resolver: None,
                reactions: Vec::new(),
            })
            .into(),
    }]);
    pull.number_posts();
    let text = plain(&view(PR, ItemKind::Pr, pull));
    assert!(
        text.contains("  ada · 2026-12-01T10:00:00Z · post2\n"),
        "{text}"
    );
    assert!(
        text.contains("    src/main.rs:42 · grace · 2026-12-03T09:00:00Z · post3\n"),
        "{text}"
    );
    assert!(
        text.contains("2026-12-03T09:30:00Z · post4 in the thread of post3\n"),
        "{text}"
    );
}

#[test]
fn reactions_show_only_where_asked() {
    let mut issue = details(34, "Crash");
    issue.comments = Some(vec![comment(1, "ada", "Same here.")]);
    let issue = view(ISSUE, ItemKind::Issue, issue);
    assert!(!plain(&issue).contains("Reactions"), "{}", plain(&issue));
    let shown = Shown {
        notes: &[],
        reactions: Reactions::Shown { emoji: false },
    };
    let text = item(&issue, &shown, &Plain);
    assert!(text.contains("    Reactions: +1 1\n"), "{text}");
}

#[test]
fn reactions_show_emoji_where_the_terminal_allows_and_names_otherwise() {
    let reactions = [
        reaction("+1", 2, true),
        reaction("heart", 1, false),
        reaction("party_parrot", 1, false),
    ];
    assert_eq!(
        reactions_text(&reactions, true),
        "👍 2 (you), ❤️ 1, party_parrot 1"
    );
    assert_eq!(
        reactions_text(&reactions, false),
        "+1 2 (you), heart 1, party_parrot 1"
    );
}

#[test]
fn notes_follow_the_url() {
    let notes = ["Relation: assigned".to_owned()];
    let shown = Shown {
        notes: &notes,
        reactions: Reactions::Hidden,
    };
    let text = item(
        &view(ISSUE, ItemKind::Issue, details(34, "Crash")),
        &shown,
        &Plain,
    );
    assert!(
        text.contains(&format!("URL:      {ISSUE}\nRelation: assigned\nState:")),
        "{text}"
    );
}

fn pull() -> Details {
    let mut pr = PrDetails::new("fix-crash".into(), "main".into(), false);
    pr.checks = vec![
        CheckResult {
            name: "build".into(),
            result: CheckState::Success,
            description: Some("Successful in 3m".into()),
        },
        CheckResult {
            name: "test".into(),
            result: CheckState::Failure,
            description: None,
        },
    ];
    pr.review = Some(ReviewState::ChangesRequested);
    pr.behind = Some(2);
    Details {
        pr: Some(pr),
        reviews: Some(Vec::new()),
        ..details(35, "Fix the crash")
    }
}

#[test]
fn a_pr_states_its_branches_review_and_each_checks_result() {
    let text = plain(&view(PR, ItemKind::Pr, pull()));
    assert!(text.starts_with("pr35: Fix the crash\n"), "{text}");
    assert!(
        text.contains("Branch:   fix-crash → main, 2 commits behind\n"),
        "{text}"
    );
    assert!(text.contains("Review:   changes_requested\n"), "{text}");
    assert!(text.contains("  build: success\n"), "{text}");
    assert!(text.contains("  test: failure\n"), "{text}");
}

#[test]
fn a_check_that_did_not_pass_shows_its_description() {
    let mut pull = pull();
    pull.pr.as_mut().unwrap().checks.push(CheckResult {
        name: "shoal/review".into(),
        result: CheckState::Failure,
        description: Some("1/1 commit reviewed, 1 finding open: s3/t9".into()),
    });
    let text = plain(&view(PR, ItemKind::Pr, pull));
    assert!(
        text.contains("  shoal/review: failure (1/1 commit reviewed, 1 finding open: s3/t9)\n"),
        "{text}"
    );
}

fn commit(id: &str, subject: &str) -> PrCommit {
    PrCommit {
        id: id.into(),
        subject: subject.into(),
        author: "Jane Doe".into(),
    }
}

#[test]
fn commits_follow_checks_in_order_with_short_ids_and_git_authors() {
    let mut pull = pull();
    pull.pr.as_mut().unwrap().commits = Some(vec![
        commit("4083579493ce993013b9bfcee66789b25d020efb", "Fix login"),
        commit("109c3ee77d5d2461c18b827f6ed9c7353c341f62", "Test login"),
    ]);
    let text = plain(&view(PR, ItemKind::Pr, pull));
    let section = concat!(
        "  test: failure\n",
        "Commits:  2\n",
        "  4083579 Fix login · Jane Doe\n",
        "  109c3ee Test login · Jane Doe\n",
    );
    assert!(text.contains(section), "{text}");
}

#[test]
fn a_commit_limit_names_the_forge_and_its_maximum() {
    let mut pull = pull();
    let pr = pull.pr.as_mut().unwrap();
    let entry = commit("4083579493ce993013b9bfcee66789b25d020efb", "Fix login");
    pr.commits = Some(vec![entry; 250]);
    pr.commit_limit = Some(250);
    let text = plain(&view(
        "https://github.com/team/app/pull/35",
        ItemKind::Pr,
        pull,
    ));
    assert!(
        text.contains("Commits:  250 (GitHub lists at most 250)"),
        "{text}"
    );
}

#[test]
fn an_empty_commit_list_differs_from_a_failed_lookup() {
    let mut pull = pull();
    let missing = plain(&view(PR, ItemKind::Pr, pull.clone()));
    assert!(!missing.contains("Commits:"), "{missing}");
    pull.pr.as_mut().unwrap().commits = Some(Vec::new());
    let empty = plain(&view(PR, ItemKind::Pr, pull));
    assert!(empty.contains("Commits:  0"), "{empty}");
}

#[test]
fn a_review_shows_its_inline_comments_at_file_and_line() {
    let mut pull = pull();
    let inline = |id, thread, line| ReviewComment {
        id: CommentId::new(id),
        post: None,
        thread: CommentId::new(thread),
        author: "grace".into(),
        created_at: "2026-12-03T10:00:00Z".into(),
        path: "src/main.rs".into(),
        line,
        body: format!("Comment {id}."),
        resolved: Some(false),
        resolver: None,
        reactions: Vec::new(),
    };
    pull.reviews = Some(vec![Review {
        author: "grace".into(),
        state: SubmittedReviewState::ChangesRequested,
        submitted_at: "2026-12-03T10:00:00Z".into(),
        commit: None,
        body: "Two problems.".into(),
        comments: vec![inline(7, 7, Some(42)), inline(8, 7, None)],
    }]);
    let text = plain(&view(PR, ItemKind::Pr, pull));
    assert!(text.contains("Reviews:  1\n"), "{text}");
    assert!(
        text.contains("  grace · changes_requested · 2026-12-03T10:00:00Z\n    Two problems.\n"),
        "{text}"
    );
    assert!(
        text.contains("    src/main.rs:42 · grace · 2026-12-03T10:00:00Z · comment 7 · unresolved\n      Comment 7.\n"),
        "{text}"
    );
    assert!(
        text.contains("    src/main.rs · grace · 2026-12-03T10:00:00Z · comment 8 in thread 7"),
        "{text}"
    );
}

#[test]
fn a_review_names_the_commit_it_covers() {
    let mut pull = pull();
    pull.reviews = Some(vec![Review {
        author: "grace".into(),
        state: SubmittedReviewState::Approved,
        submitted_at: "2026-12-03T10:00:00Z".into(),
        commit: Some(CommitId::from("0123456789abcdef0123456789abcdef01234567")),
        body: String::new(),
        comments: Vec::new(),
    }]);
    let text = plain(&view(PR, ItemKind::Pr, pull));
    assert!(
        text.contains("  grace · approved · 2026-12-03T10:00:00Z · commit 0123456789ab\n"),
        "{text}"
    );
}

#[test]
fn a_pr_ends_with_the_logs_of_its_failed_checks() {
    let mut pull = view(PR, ItemKind::Pr, pull());
    pull.check_logs = vec![CheckLog {
        url: PR.into(),
        name: "test".into(),
        job_url: Some("https://forge.example/team/app/actions/runs/9/jobs/1".into()),
        text: "assertion failed".into(),
        truncated: true,
        failure: JobFailure {
            step: Some("cargo test".into()),
            ending: Some(JobEnding::Reported),
            failed_tests: FailedTests::default(),
        },
    }];
    let text = plain(&pull);
    let log = format!(
        "\n{PR}: test\nJob: https://forge.example/team/app/actions/runs/9/jobs/1\n\
         Failed step: cargo test\n[showing the end of the log]\nassertion failed\n"
    );
    assert!(text.ends_with(&log), "{text}");
}

#[test]
fn a_cut_off_check_log_names_its_failed_tests_and_ends_with_the_cut() {
    let log = CheckLog {
        url: PR.into(),
        name: "test".into(),
        job_url: None,
        text: "FAIL [ 0.1s] app tests::login\nPASS [ 0.1s] app tests::logout".into(),
        truncated: false,
        failure: JobFailure {
            step: Some("cargo nextest run".into()),
            ending: Some(JobEnding::CutOff),
            failed_tests: FailedTests {
                names: vec!["app tests::login".into()],
                unlisted: 2,
            },
        },
    };
    let text = check_log(&log);
    let header =
        "Failed step: cargo nextest run\nFailed tests:\n  app tests::login\n  and 2 more\nFAIL";
    assert!(text.contains(header), "{text}");
    assert!(text.contains("logout\n[the log stops mid-step"), "{text}");
}

#[test]
fn an_unread_item_names_its_kind_and_why() {
    let mut issue = view(ISSUE, ItemKind::Issue, details(34, "Crash"));
    issue.details = None;
    issue.errors = vec!["not found".into()];
    let text = plain(&issue);
    assert_eq!(text, format!("Issue\nURL:      {ISSUE}\nnot found\n"));
}

#[test]
fn an_issue_names_the_issues_that_block_it_and_those_it_blocks() {
    let mut issue = details(34, "Crash");
    let item = |number: u64, title: &str, open| DependentItem {
        url: format!("https://forge.example/team/app/issues/{number}")
            .parse()
            .unwrap(),
        title: title.into(),
        open,
    };
    issue.dependencies = Some(IssueDependencies {
        blocked_by: vec![item(12, "Parser", true), item(13, "Lexer", false)],
        blocks: vec![item(40, "Release", true)],
    });
    let text = plain(&view(ISSUE, ItemKind::Issue, issue));
    assert!(
        text.contains(
            "Blocked by: 2\n  https://forge.example/team/app/issues/12 · open · Parser\n  \
             https://forge.example/team/app/issues/13 · closed · Lexer\n"
        ),
        "{text}"
    );
    assert!(
        text.contains("Blocks: 1\n  https://forge.example/team/app/issues/40 · open · Release\n"),
        "{text}"
    );
}

#[test]
fn an_issue_without_dependencies_has_no_dependency_section() {
    let mut issue = details(34, "Crash");
    issue.dependencies = Some(IssueDependencies {
        blocked_by: Vec::new(),
        blocks: Vec::new(),
    });
    let text = plain(&view(ISSUE, ItemKind::Issue, issue));
    assert!(
        !text.contains("Blocked by") && !text.contains("Blocks"),
        "{text}"
    );
}
