use quay_core::{
    Msg,
    fixtures::{message, model_with, space, workspace},
    views::{
        Main,
        status::Status,
        thread::{EarlierSession, ThreadView},
    },
};
use shoal_protocol::subscriptions::records::Record;

use super::empty_hint;

/// The thread of a space, with `records` beside the space's own.
fn view(mut records: Vec<Record>) -> ThreadView {
    records.push(space(workspace("w1", 1, "fix", 0)));
    let mut model = model_with(records);
    model.update(Msg::SelectSpace("w1".into()));
    match model.screen().main {
        Main::Thread(view) => *view,
        main => panic!("expected a thread, got {main:?}"),
    }
}

fn in_status(status: Status) -> ThreadView {
    let mut view = view(Vec::new());
    view.header.status = status;
    view
}

#[test]
fn an_empty_session_says_what_it_waits_for_by_the_thread_s_status() {
    let hint = |status| empty_hint(&in_status(status), &[]);
    let queued = hint(Status::Queued).unwrap_or_default();
    assert!(queued.contains("agent queue"), "{queued}");
    let idle = hint(Status::Idle).unwrap_or_default();
    assert!(idle.contains("Nothing here yet"), "{idle}");
    assert_eq!(hint(Status::Working), None);
}

#[test]
fn a_session_that_shows_something_says_nothing_more() {
    let to_agent = message(1, &workspace("w1", 1, "fix", 0), "start here", 0);
    let written = view(vec![Record::Alert(to_agent)]);
    assert!(!written.timeline.is_empty());
    assert_eq!(empty_hint(&written, &written.timeline), None);

    let mut lost = in_status(Status::Idle);
    lost.session_lost = Some("no session".to_owned());
    assert_eq!(empty_hint(&lost, &[]), None);

    let mut earlier = in_status(Status::Idle);
    earlier.earlier = Some(EarlierSession {
        reading: false,
        failure: None,
        read: Msg::ClosePalette,
    });
    assert_eq!(empty_hint(&earlier, &[]), None);
}
