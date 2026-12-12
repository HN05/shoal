use shoal_forge_types::activity::status::ReviewState;
use shoal_forge_types::items::item::ItemState;
use shoal_forge_types::items::link::LinkKind;
use shoal_protocol::list_status::ListStatus;
use shoal_protocol::progress::RecordedBlocker;
use shoal_protocol::state::BlockerKind;
use shoal_protocol::status_lines::{
    Blocking, Checks, IssueLine, LinkedPr, Party, PrState, RunLine, RunState, ThreadLine,
};
use shoal_protocol::threads::ThreadKind;

use super::*;
use crate::stand_in::{StandIn, stand_in, url};

async fn lines_of(daemon: &StandIn, context: Option<&str>, selectors: &[&str]) -> Vec<StatusLine> {
    let context = context.map(|id| SpaceId::from(id.to_owned()));
    let selectors: Vec<Query> = (selectors.iter())
        .map(|text| text.parse().unwrap())
        .collect();
    let page = Page::default();
    let lines = status_lines(daemon, Caller::root(), context.as_ref(), &selectors, &page);
    lines.await.unwrap().lines
}

async fn line(selector: &str) -> Line {
    let mut lines = lines_of(&stand_in(), None, &[selector]).await;
    assert_eq!(lines.len(), 1, "{lines:?}");
    lines.remove(0).line
}

#[tokio::test]
async fn a_space_line_names_its_machine_and_the_state_of_its_own_prs() {
    let lines = lines_of(&stand_in(), Some("three"), &["s3"]).await;
    let Line::Space(space) = &lines[0].line else {
        panic!("{lines:?}");
    };
    assert_eq!(space.status, ListStatus::Working);
    assert_eq!(space.machine, Some("m1".parse().unwrap()));
    let state = PrState {
        state: Some(ItemState::Open),
        checks: Some(Checks::Failed {
            names: vec!["ci.yml".into()],
        }),
        review: Some(ReviewState::ChangesRequested),
        ..PrState::default()
    };
    let pr = LinkedPr {
        selector: "pr42".parse().unwrap(),
        state,
    };
    assert_eq!(space.prs, vec![pr], "a related item is no PR of its own");
}

#[tokio::test]
async fn a_space_line_names_its_blockers_by_their_selectors_where_they_have_one() {
    let mut daemon = stand_in();
    let blocker = |kind, target: &str| RecordedBlocker {
        kind,
        target: target.into(),
        name: target.into(),
        reason: "waits".into(),
        lookup_failed: None,
    };
    daemon.spaces[2].blockers = vec![
        blocker(BlockerKind::Issue, &url(LinkKind::Issue, 7).to_string()),
        blocker(BlockerKind::Space, "three"),
        blocker(BlockerKind::Issue, "https://elsewhere.example/a/b/issues/1"),
    ];
    let lines = lines_of(&daemon, None, &["s6"]).await;
    let Line::Space(space) = &lines[0].line else {
        panic!("{lines:?}");
    };
    let entity = |text: &str| Blocking::Entity {
        selector: text.parse().unwrap(),
    };
    let named = Blocking::Named {
        name: "issue https://elsewhere.example/a/b/issues/1".into(),
    };
    assert_eq!(space.blockers, vec![entity("r12/i7"), entity("s3"), named]);
}

#[tokio::test]
async fn a_machine_and_a_repository_count_what_they_hold() {
    let Line::Machine(machine) = line("m2").await else {
        panic!("m2 is a machine");
    };
    assert!(!machine.online, "{machine:?}");
    let Line::Repository(repository) = line("r12").await else {
        panic!("r12 is a repository");
    };
    assert_eq!((repository.spaces, repository.open_prs), (3, Some(3)));
}

#[tokio::test]
async fn a_repository_whose_forge_another_machine_reads_has_no_pr_count() {
    let Line::Repository(repository) = line("r9").await else {
        panic!("r9 is a repository");
    };
    assert_eq!(repository.open_prs, None);
}

#[tokio::test]
async fn an_issue_line_counts_the_spaces_whose_own_work_it_is() {
    let issue = IssueLine {
        title: "Issue 7".into(),
        state: ItemState::Open,
        spaces: 1,
    };
    assert_eq!(line("r12/i7").await, Line::Issue(issue));
}

#[tokio::test]
async fn a_failed_run_names_its_failed_jobs() {
    let run = RunLine {
        workflow: Some("ci.yml".into()),
        state: RunState::Failed,
        failed_jobs: vec!["test".into()],
    };
    assert_eq!(line("r12/ci2765").await, Line::Ci(run));
}

#[tokio::test]
async fn a_pr_line_carries_its_title_and_draft_state() {
    let Line::Pr(pr) = line("r12/pr43").await else {
        panic!("pr43 is a PR");
    };
    assert_eq!(pr.title, "PR 43");
    assert_eq!(pr.state.checks, Some(Checks::Pending));
}

#[tokio::test]
async fn a_thread_line_names_its_kind() {
    let thread = ThreadLine {
        name: "Which database?".into(),
        thread: ThreadKind::Question,
        resolved: None,
        waiting_on: None,
    };
    assert_eq!(line("s3/t2").await, Line::Thread(thread));
}

#[tokio::test]
async fn an_alert_line_carries_its_first_line() {
    let Line::Alert(alert) = line("a8").await else {
        panic!("a8 is an alert");
    };
    assert_eq!((alert.message.as_str(), alert.read), ("hello", false));
    assert_eq!(
        alert.from,
        Party::Unnumbered {
            name: String::new()
        }
    );
}

#[tokio::test]
async fn an_item_whose_forge_another_machine_reads_says_why_it_has_no_state() {
    let lines = lines_of(&stand_in(), None, &["m2/i"]).await;
    let Line::Unread { error } = &lines[0].line else {
        panic!("{lines:?}");
    };
    assert!(error.contains("registered on another machine"), "{error}");
    assert!(matches!(lines[1].line, Line::Issue(_)), "{lines:?}");
}
