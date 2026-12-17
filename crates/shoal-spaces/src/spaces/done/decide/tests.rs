use std::path::Path;

use shoal_coordination::follow_ups::FollowUps as CoordinationFollowUps;
use shoal_daemon_base::signals::Wake;
use shoal_protocol::{agent_ends::EndCause, assignments::Done, test_support, threads::CloseCause};

use super::{Recorded, Request, completion, done, integrated, undone};
use crate::{
    follow_ups::{FollowUp, FollowUps},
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

fn decided(recorded: Recorded, request: Request) -> FollowUps {
    done(&space(), &finished(), recorded, request).unwrap()
}

#[test]
fn done_stops_the_demos() {
    let follow_ups = decided(replaced(), STOPS_DEMOS);

    let stop = FollowUp::StopDemos(space().id);
    assert!(follow_ups.calls().contains(&stop), "{follow_ups:#?}");
}

#[test]
fn done_that_keeps_demos_leaves_them_running() {
    let request = Request {
        keep_demos: true,
        ..STOPS_DEMOS
    };

    let follow_ups = decided(replaced(), request);

    let stop = FollowUp::StopDemos(space().id);
    assert!(!follow_ups.calls().contains(&stop), "{follow_ups:#?}");
}

#[test]
fn done_ends_the_runs_runners_hold() {
    let follow_ups = decided(replaced(), STOPS_DEMOS);

    let end = FollowUp::EndHandedRuns(space().id);
    assert!(follow_ups.calls().contains(&end), "{follow_ups:#?}");
}

#[test]
fn done_runs_what_its_writers_returned() {
    let follow_ups = decided(replaced(), STOPS_DEMOS);

    let settle = FollowUp::SettleAgents(space().id);
    assert!(follow_ups.calls().contains(&settle), "{follow_ups:#?}");
}

#[test]
fn done_tells_other_machines_the_space_closed() {
    let follow_ups = decided(replaced(), STOPS_DEMOS);

    let closed = Followed::Closed(CloseCause::Completion);
    let told = FollowUp::TellOtherMachines(space().id, closed);
    assert!(follow_ups.calls().contains(&told), "{follow_ups:#?}");
}

#[test]
fn done_leaves_the_agent_nothing_to_restore() {
    let follow_ups = decided(replaced(), STOPS_DEMOS);

    let id = space().id;
    let forget = FollowUp::ForgetLastSessions(id.clone());
    let cancel = FollowUp::CancelStoppedRestores(id, EndCause::WorkDone);
    assert!(
        follow_ups.calls().contains(&forget) && follow_ups.calls().contains(&cancel),
        "{follow_ups:#?}"
    );
}

#[test]
fn done_that_only_closed_threads_names_them_to_the_coordinator() {
    let recorded = Recorded {
        closed: vec![shoal_protocol::item_numbers::ItemNumber {
            space: 4.into(),
            item: 2,
        }],
        ..Recorded::default()
    };

    let follow_ups = decided(recorded, STOPS_DEMOS);

    let notice = follow_ups.calls().iter().find_map(|call| match call {
        FollowUp::Notify(notice) if notice.kind == AlertKind::SpaceDone => Some(notice),
        _ => None,
    });
    let message = notice.map(|notice| notice.message.as_str());
    assert!(
        message.is_some_and(|message| message.contains("closed thread s4/t2")),
        "{follow_ups:#?}"
    );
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
    let announcing = || FollowUp::Coordination(CoordinationFollowUps::default());

    let (_, follow_ups) = undone(
        &space(),
        Some((finished(), written())),
        FollowUps::call(announcing()),
    )
    .unwrap();

    let reopened =
        FollowUp::TellOtherMachines(space().id, Followed::Reopened(CloseCause::Completion));
    let at = |call: &FollowUp| follow_ups.calls().iter().position(|made| made == call);
    let order = (at(&announcing()), at(&reopened));
    assert!(
        matches!(order, (Some(announced), Some(reopened)) if announced < reopened),
        "{follow_ups:#?}"
    );
}

mod properties;
