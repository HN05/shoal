use shoal_forge_types::activity::status::ReviewState;
use shoal_forge_types::items::item::ItemState;
use shoal_forge_types::items::link::LinkKind;
use shoal_protocol::item_numbers::{ItemKind, ItemNumber};
use shoal_protocol::list_status::ListStatus;
use shoal_protocol::model::SpaceTask;
use shoal_protocol::progress::RecordedBlocker;
use shoal_protocol::state::BlockerKind;
use shoal_protocol::status_lines::{
    Blocking, Checks, IssueLine, LinkedPr, Party, PostLine, PrState, QueuePlace, RunLine, RunState,
    ThreadLine,
};
use shoal_protocol::threads::ThreadKind;

use super::*;
use crate::daemon::{Measured, Place, SpaceFacts};
use crate::stand_in::{StandIn, stand_in, thread, url};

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
async fn the_machine_alone_measures_its_line_and_goes_unnamed_on_its_spaces() {
    let mut daemon = stand_in();
    daemon
        .machines
        .retain(|machine| machine.id.as_str() == "m-one");
    daemon.machines[0].place = Place::Alone;
    daemon.measured = Measured {
        memory_free: Some(1 << 30),
        paused: true,
    };
    let (machine, space) = (
        lines_of(&daemon, None, &["m."]),
        lines_of(&daemon, None, &["s3"]),
    );
    let (machine, space) = (machine.await.remove(0).line, space.await.remove(0).line);
    let (Line::Machine(machine), Line::Space(space)) = (machine, space) else {
        panic!("m. is a machine and s3 a space");
    };
    assert_eq!((machine.memory_free, machine.paused), (Some(1 << 30), true));
    assert_eq!(space.machine, None, "{space:?}");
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
async fn a_pr_line_says_whether_its_queued_pr_is_in_the_batch() {
    let daemon = StandIn {
        queued: vec![42, 43],
        in_batch: vec![43],
        ..stand_in()
    };
    let places = [
        ("r12/pr42", QueuePlace::Queued),
        ("r12/pr43", QueuePlace::InBatch),
    ];
    for (selector, place) in places {
        let mut lines = lines_of(&daemon, None, &[selector]).await;
        let Line::Pr(pr) = lines.remove(0).line else {
            panic!("{selector} is a PR");
        };
        assert_eq!(pr.state.queue, Some(place), "{selector}");
    }
}

#[tokio::test]
async fn a_pr_line_whose_queue_is_unread_keeps_the_rest_and_says_so() {
    let daemon = StandIn {
        queue_error: Some("the default branch is unknown"),
        ..stand_in()
    };
    let mut lines = lines_of(&daemon, None, &["r12/pr43"]).await;
    let Line::Pr(pr) = lines.remove(0).line else {
        panic!("pr43 is a PR");
    };
    assert_eq!(pr.state.checks, Some(Checks::Pending));
    assert_eq!(pr.state.queue, None);
    let error = pr.state.error.unwrap();
    assert_eq!(error, "merge queue unread: the default branch is unknown");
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
async fn a_thread_older_than_its_space_s_listing_still_has_a_line() {
    let mut daemon = stand_in();
    let older = thread((3, 1), "three", "six");
    daemon.numbered.insert(older.number, ItemKind::Thread);
    daemon.older_threads.push(older);
    let lines = lines_of(&daemon, None, &["s3/t1"]).await;
    assert!(matches!(lines[0].line, Line::Thread(_)), "{lines:?}");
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
    assert_eq!(alert.to, [Party::User]);
}

#[tokio::test]
async fn an_alert_to_a_set_is_one_line_that_names_each_recipient() {
    let daemon = StandIn {
        alerts: crate::stand_in::alert_to_set(20, "three", &[("five", 5, true), ("six", 6, false)]),
        ..stand_in()
    };
    let lines = lines_of(&daemon, None, &["a20"]).await;
    let [
        StatusLine {
            line: Line::Alert(alert),
            ..
        },
    ] = &lines[..]
    else {
        panic!("{lines:?}");
    };
    let to = ["s5", "s6"].map(|space| Party::Space {
        selector: space.parse().unwrap(),
    });
    assert_eq!(alert.to, to);
    assert!(!alert.read);
}

#[tokio::test]
async fn an_alert_line_renders_the_references_of_its_first_line() {
    let Line::Alert(alert) = line("a9").await else {
        panic!("a9 is an alert");
    };
    assert_eq!(alert.message, "Rebase onto s4 (four, working)");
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

#[tokio::test]
async fn a_thread_whose_space_the_caller_does_not_read_is_read_directly() {
    let mut daemon = stand_in();
    let opened = thread((4, 3), "four", "three");
    daemon.numbered.insert(opened.number, ItemKind::Thread);
    daemon.older_threads.push(opened);
    let lines = lines_of(&daemon, None, &["s4/t3"]).await;
    assert!(matches!(lines[0].line, Line::Thread(_)), "{lines:?}");
}

#[tokio::test]
async fn one_entity_s_line_warns_of_the_spaces_the_hub_left_out() {
    let mut daemon = stand_in();
    daemon.unreachable = Some("the hub is offline".into());
    let (selectors, page) = (["r12/i7".parse().unwrap()], Page::default());
    let lines = status_lines(&daemon, Caller::root(), None, &selectors, &page);
    let lines = lines.await.unwrap();
    assert!(!lines.partial.is_empty(), "{lines:?}");
}

#[tokio::test]
async fn an_approval_request_outlives_the_space_that_made_it() {
    let mut daemon = stand_in();
    let removed = ItemNumber {
        space: shoal_ids::space_ids::SpaceNumber::new(9),
        item: 4,
    };
    daemon.numbered.insert(removed, ItemKind::Approval);
    let lines = lines_of(&daemon, None, &["s9/ap4"]).await;
    assert!(matches!(lines[0].line, Line::Approval(_)), "{lines:?}");
}

#[tokio::test]
async fn a_post_s_line_names_its_sender_and_its_first_line_with_its_references() {
    let expected = Line::Post(PostLine {
        from: Party::Space {
            selector: "s6".parse().unwrap(),
        },
        text: "Postgres like s4 (four, working)?".into(),
    });
    assert_eq!(line("s3/t2/post1").await, expected);
}

#[tokio::test]
async fn a_review_s_line_names_its_workspace_and_its_status() {
    let Line::Review(review) = line("s3/review2").await else {
        panic!("a review's selector shows its review");
    };
    assert_eq!(review.workspace.to_string(), "three");
    assert!(review.status.starts_with("finished"), "{}", review.status);
}

#[tokio::test]
async fn a_review_another_machine_keeps_says_where_to_read_it() {
    let mut daemon = stand_in();
    daemon
        .reviews_elsewhere
        .push(SpaceId::from("three".to_owned()));
    let lines = lines_of(&daemon, None, &["s3/review2"]).await;
    let Line::Unread { error } = &lines[0].line else {
        panic!("{lines:?}");
    };
    assert!(error.contains("another machine"), "{error}");
}

#[tokio::test]
async fn a_task_space_named_alone_has_a_task_line() {
    let expected = Line::Task(TaskLine {
        name: "ci-test".into(),
        task: SpaceTask::CiJob,
        status: ListStatus::Queued,
    });
    assert_eq!(line("s8").await, expected);
}

#[tokio::test]
async fn a_task_line_is_refused_to_a_caller_who_cannot_read_its_space() {
    let mut daemon = stand_in();
    let job = SpaceFacts {
        id: SpaceId::from("job".to_owned()),
        ..daemon.unread[0].clone()
    };
    daemon.unread.push(job);
    let (selectors, page) = (["s8".parse().unwrap()], Page::default());

    let lines = status_lines(&daemon, Caller::root(), None, &selectors, &page);

    let error = format!("{:#}", lines.await.unwrap_err());
    assert!(error.contains("s8 is not a space you read"), "{error}");
}

#[tokio::test]
async fn a_task_space_is_refused_beside_another_selector_and_in_a_relation() {
    for selectors in [&["s8", "s3"][..], &["s8/s"]] {
        let selectors: Vec<Query> = (selectors.iter())
            .map(|text| text.parse().unwrap())
            .collect();
        let (daemon, page) = (stand_in(), Page::default());
        let lines = status_lines(&daemon, Caller::root(), None, &selectors, &page);
        let error = format!("{:#}", lines.await.unwrap_err());
        assert!(error.contains("CI job's task space"), "{error}");
    }
}
