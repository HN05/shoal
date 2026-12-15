use super::*;

fn item(url: &str, kind: crate::forge::items::link::ItemKind) -> ItemView {
    use crate::forge::{activity::view::Details, items::item::ItemState};
    ItemView {
        url: url.parse().unwrap(),
        kind,
        details: Some(Details {
            number: 34,
            title: "日本語 to the".into(),
            state: ItemState::Open,
            author: "ada".into(),
            created_at: "2026-12-01T09:00:00Z".into(),
            labels: Vec::new(),
            assignees: Vec::new(),
            milestone: None,
            body: "body".into(),
            pr: None,
            comments: Some(Vec::new()),
            reviews: None,
            reactions: Vec::new(),
            dependencies: None,
        }),
        check_logs: Vec::new(),
        errors: Vec::new(),
    }
}

#[test]
fn an_issues_subject_is_the_whole_issue_ending_with_what_shoal_reports() {
    let url = "https://forge.example/team/repo/issues/34";
    let subject = Subject::item(&item(url, ItemKind::Issue)).unwrap();
    let text = &subject.text;
    assert!(
        text.starts_with(&format!("i34: 日本語 to the\nURL:      {url}\n")),
        "{text}"
    );
    assert!(text.contains("\n  body\n"), "{text}");
    assert!(text.contains("whole issue"), "{text}");
    assert!(!text.contains("shows the rest"), "{text}");
    let fields = subject.issue.unwrap();
    assert_eq!((fields.number, fields.url.as_str()), (34, url));
}

#[test]
fn a_prs_subject_is_the_whole_pr_without_issue_fields() {
    let url = "https://forge.example/team/repo/pulls/34";
    let subject = Subject::item(&item(url, ItemKind::Pr)).unwrap();
    assert!(subject.text.starts_with("pr34: "), "{}", subject.text);
    assert!(subject.text.contains("whole PR"), "{}", subject.text);
    assert!(subject.issue.is_none());
}

#[test]
fn a_subject_longer_than_a_first_message_holds_points_to_shoal_view() {
    let url = "https://forge.example/team/repo/issues/34";
    let mut view = item(url, ItemKind::Issue);
    if let Some(details) = &mut view.details {
        details.body = "line\n".repeat(ITEM_BYTES);
    }
    let text = Subject::item(&view).unwrap().text;
    assert!(text.len() < 2 * ITEM_BYTES, "{} bytes", text.len());
    let ending = &text[text.len() - 300..];
    assert!(ending.contains("text stops here"), "{ending}");
    assert!(ending.contains(&format!("`shoal view {url}`")), "{ending}");
}

#[test]
fn a_partly_read_item_is_not_called_whole_and_points_to_shoal_view() {
    let url = "https://forge.example/team/repo/issues/34";
    let mut view = item(url, ItemKind::Issue);
    view.errors = vec!["comments lookup failed: HTTP 502".into()];
    let text = Subject::item(&view).unwrap().text;
    assert!(
        text.contains("comments lookup failed: HTTP 502\n"),
        "{text}"
    );
    assert!(!text.contains("the whole issue"), "{text}");
    assert!(text.contains("failed lookups"), "{text}");
    assert!(text.contains(&format!("`shoal view {url}`")), "{text}");
}

#[test]
fn a_shortened_item_names_the_comments_it_leaves_out() {
    let url = "https://forge.example/team/repo/pulls/34";
    let view = item(url, ItemKind::Pr);
    let oldest = item_ending(&view, LeftOut::OldestComments(3));
    assert!(oldest.contains("3 oldest comments"), "{oldest}");
    assert!(oldest.contains(&format!("`shoal view {url}`")), "{oldest}");
    let cut = item_ending(&view, LeftOut::Rest { comments: 2 });
    assert!(cut.contains("2 comments"), "{cut}");
    assert!(cut.contains("text stops here"), "{cut}");
    assert!(cut.contains(&format!("`shoal view {url}`")), "{cut}");
}

#[test]
fn an_unread_item_is_no_subject() {
    let mut view = item("https://forge.example/team/repo/issues/34", ItemKind::Issue);
    view.details = None;
    view.errors = vec!["HTTP 404".into()];
    let error = Subject::item(&view).unwrap_err().to_string();
    assert!(error.contains("HTTP 404"), "{error}");
}

#[test]
fn a_runs_subject_states_where_it_ran_how_it_ended_and_what_failed() {
    use crate::forge::{
        ci::{JobState, check_state::CheckState, run_action::Run, run_view::RunJob},
        numbers::{JobId, RunId},
    };
    let url: ItemRef = "https://forge.example/team/app/actions/runs/2765"
        .parse()
        .unwrap();
    let job = |id, name: &str, state| RunJob {
        id: JobId::new(id),
        name: name.into(),
        state,
        result: None,
        url: None,
        handle: None,
        attempt: None,
        started_at: None,
        finished_at: None,
    };
    let mut view = RunView {
        run: Run {
            id: RunId::new(9),
            url: url.to_string(),
            branch: Some("v1.4.0".into()),
            workflow: Some("release.yml".into()),
            commit: Some("0123abc".into()),
            pull: None,
            state: JobState::Failed,
            result: Some(CheckState::Failure),
            waiting: false,
            pull_head: None,
            finish: None,
            fork: false,
        },
        jobs: vec![
            job(1, "build", JobState::Finished),
            job(2, "publish", JobState::Failed),
            job(3, "notify", JobState::Failed),
        ],
        logs: Vec::new(),
        errors: Vec::new(),
    };
    let run = Subject::run(&url, &view).unwrap();
    let text = Subject::for_start(Some(run), Some("Explain the failure".into()))
        .unwrap()
        .first_message("Check the logs.");
    assert!(
        text.starts_with(&format!("CI run: release.yml ci2765 on v1.4.0\n{url}\n")),
        "{text}"
    );
    assert!(text.contains("0123abc"), "{text}");
    assert!(text.contains("State: failed (failure)"), "{text}");
    assert!(text.contains("Failed jobs: publish, notify\n"), "{text}");
    assert!(text.contains(&format!("`shoal view {url}`")), "{text}");
    assert!(
        text.ends_with("\n\nExplain the failure\n\nCheck the logs."),
        "{text}"
    );
    view.run.state = JobState::Running;
    view.jobs.clear();
    let running = Subject::run(&url, &view).unwrap().text;
    assert!(running.contains("State: running\n"), "{running}");
    assert!(!running.contains("Failed jobs"), "{running}");
}
