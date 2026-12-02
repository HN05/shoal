use std::path::Path;

use shoal_coordination::follow_ups::FollowUps as CoordinationFollowUps;
use shoal_daemon_base::signals::Wake;
use shoal_protocol::{assignments::Done, test_support, threads::CloseCause};

use super::{Recorded, Request, completion, done, integrated, undone};
use crate::{
    follow_ups::{FollowUp, FollowUps, Notice},
    model::{Completion, Space},
    notifications::AlertKind,
    opened_elsewhere::Followed,
};

fn space() -> Space {
    test_support::chat("chat", None, "chat", Path::new("/root"))
}

fn finished() -> Completion {
    completion(Done::default(), "abc".to_owned().into(), Vec::new(), false)
}

/// What a completion's own writers return in these tests.
fn written() -> FollowUps {
    FollowUps::wake(Wake::Cleanup).then(FollowUp::SettleAgents(space().id))
}

fn replaced() -> Recorded {
    Recorded {
        replaced: true,
        follow_ups: written(),
        ..Recorded::default()
    }
}

const STOPS_DEMOS: Request = Request {
    keep_demos: false,
    runs_hook: false,
};

fn notice(message: &str) -> FollowUp {
    let space = space();
    FollowUp::Notify(Notice {
        name: space.name,
        id: space.id,
        kind: AlertKind::SpaceDone,
        message: message.to_owned(),
    })
}

/// What follows every recorded completion, after its writers' follow-ups.
fn after_written(follow_ups: FollowUps) -> FollowUps {
    let id = space().id;
    follow_ups
        .then(FollowUp::TellOtherMachines(
            id.clone(),
            Followed::Closed(CloseCause::Completion),
        ))
        .then(FollowUp::ForgetLastSessions(id.clone()))
        .then(FollowUp::CancelStoppedRestores(id))
}

#[test]
fn done_stops_the_demos_and_tells_the_coordinator() {
    let follow_ups = done(&space(), &finished(), replaced(), STOPS_DEMOS).unwrap();

    let stopped = FollowUps::call(FollowUp::StopDemos(space().id)).and(written());
    let expected = after_written(stopped).then(notice("finished; no cleanup requested"));
    assert_eq!(follow_ups, expected);
}

#[test]
fn done_that_keeps_demos_leaves_them_running() {
    let request = Request {
        keep_demos: true,
        ..STOPS_DEMOS
    };

    let follow_ups = done(&space(), &finished(), replaced(), request).unwrap();

    let expected = after_written(written()).then(notice("finished; no cleanup requested"));
    assert_eq!(follow_ups, expected);
}

#[test]
fn done_that_changed_progress_publishes_it() {
    let recorded = Recorded {
        progressed: true,
        ..Recorded::default()
    };
    let request = Request {
        keep_demos: true,
        ..STOPS_DEMOS
    };

    let follow_ups = done(&space(), &finished(), recorded, request).unwrap();

    let id = space().id;
    let expected = FollowUps::default()
        .then(FollowUp::TellOtherMachines(
            id.clone(),
            Followed::Closed(CloseCause::Completion),
        ))
        .then(FollowUp::PublishProgress(id.clone()))
        .then(FollowUp::ForgetLastSessions(id.clone()))
        .then(FollowUp::CancelStoppedRestores(id))
        .then(notice("finished; no cleanup requested"));
    assert_eq!(follow_ups, expected);
}

#[test]
fn done_that_only_closed_threads_names_them() {
    let recorded = Recorded {
        closed: vec!["4.2".parse().unwrap()],
        ..Recorded::default()
    };
    let request = Request {
        keep_demos: true,
        ..STOPS_DEMOS
    };

    let follow_ups = done(&space(), &finished(), recorded, request).unwrap();

    let message = "finished; no cleanup requested; closed thread 4.2";
    let expected = after_written(FollowUps::default()).then(notice(message));
    assert_eq!(follow_ups, expected);
}

#[test]
fn done_that_changed_nothing_is_refused() {
    let refused = done(&space(), &finished(), Recorded::default(), STOPS_DEMOS);

    let error = format!("{:#}", refused.unwrap_err());
    assert!(error.contains("already marked done"), "{error}");
}

#[test]
fn done_that_changed_nothing_still_reruns_its_hook() {
    let request = Request {
        runs_hook: true,
        ..STOPS_DEMOS
    };

    let follow_ups = done(&space(), &finished(), Recorded::default(), request);

    assert!(follow_ups.is_ok(), "{follow_ups:?}");
}

#[test]
fn completion_requests_cleanup_when_the_settings_do() {
    let by_default = completion(Done::default(), "abc".to_owned().into(), Vec::new(), true);

    assert!(by_default.cleanup);
}

#[test]
fn integrated_keeps_what_the_recorded_completion_says() {
    let recorded = Completion {
        cleanup: true,
        summary: Some("Fixed".to_owned()),
        ..finished()
    };

    let completion = integrated(Some(recorded.clone()), "def".to_owned().into());

    let expected = Completion {
        head: "def".to_owned().into(),
        integrated: true,
        ..recorded
    };
    assert_eq!(completion, expected);
}

#[test]
fn integrated_without_a_completion_requests_no_cleanup() {
    let completion = integrated(None, "def".to_owned().into());

    assert!(
        completion.integrated && !completion.cleanup,
        "{completion:?}"
    );
}

#[test]
fn undone_refuses_a_space_not_marked_done() {
    let refused = undone(&space(), None, FollowUps::default());

    let error = format!("{:#}", refused.unwrap_err());
    assert!(error.contains("not marked done"), "{error}");
}

#[test]
fn undone_reopens_elsewhere_after_announcing() {
    let announced = FollowUps::call(FollowUp::Coordination(CoordinationFollowUps::default()));

    let (completion, follow_ups) =
        undone(&space(), Some((finished(), written())), announced).unwrap();

    let reopened = FollowUps::call(FollowUp::Coordination(CoordinationFollowUps::default())).then(
        FollowUp::TellOtherMachines(space().id, Followed::Reopened(CloseCause::Completion)),
    );
    assert_eq!(completion, finished());
    assert_eq!(follow_ups, reopened.and(written()));
}

mod properties;
