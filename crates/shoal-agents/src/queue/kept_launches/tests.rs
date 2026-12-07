use shoal_ids::agent_session_ids::AgentSessionId;
use shoal_protocol::protocol::operations::QueuedLaunch;

use super::*;

fn start() -> QueuedStart {
    QueuedStart {
        launch: QueuedLaunch::new("claude".into()),
        pr: None,
    }
}

fn here() -> QueuedStart {
    let mut start = start();
    start.launch.here = true;
    start
}

fn forked() -> QueuedStart {
    let mut start = start();
    start.launch.fork = Some(AgentSessionId::from("parent"));
    start
}

fn waiting(start: QueuedStart, held: bool) -> Option<Waiting> {
    Some(Waiting { start, held })
}

fn failed(start: QueuedStart, error: &str, set_aside: bool) -> Option<Failed> {
    Some(Failed {
        start,
        error: error.to_owned(),
        set_aside,
    })
}

fn failure(kept: Option<KeptLaunch>) -> Option<Option<String>> {
    kept.map(|kept| kept.failed)
}

#[test]
fn a_space_without_a_launch_keeps_none() {
    assert_eq!(kept(None, None), None);
}

/// A launch waiting for no more than admission and preparation waits for
/// the resume of its space's agents wherever the space opens.
#[test]
fn a_waiting_launch_waits_for_the_resume() {
    let kept = kept(waiting(start(), false), None);
    assert_eq!(kept, Some(KeptLaunch::waiting(start())));
}

/// What a waiting launch waits for stays with this machine's queue, so the
/// launch is kept failed with why.
#[test]
fn a_waiting_launch_whose_wait_stays_behind_is_kept_failed() {
    let held = kept(waiting(start(), true), None);
    assert_eq!(failure(held), Some(Some(HELD.to_owned())));
    let in_terminal = kept(waiting(here(), false), None);
    assert_eq!(failure(in_terminal), Some(Some(HERE.to_owned())));
    let forking = kept(waiting(forked(), false), None);
    assert_eq!(failure(forking), Some(Some(FORK.to_owned())));
}

/// A launch whose start failed keeps its error, so the space it opens
/// in shows it failed rather than having no agent at all.
#[test]
fn a_failed_launch_keeps_its_error() {
    let kept = kept(None, failed(start(), "no claude on PATH", false));
    assert_eq!(failure(kept), Some(Some("no claude on PATH".to_owned())));
}

/// A launch set aside as its space moved never failed, so it waits for the
/// resume again, unless what it needs stays behind.
#[test]
fn a_launch_set_aside_waits_unless_its_wait_stays_behind() {
    let set_aside = kept(None, failed(start(), "set aside", true));
    assert_eq!(failure(set_aside), Some(None));
    let forking = kept(None, failed(forked(), "set aside", true));
    assert_eq!(failure(forking), Some(Some(FORK.to_owned())));
}

/// A new launch replaces a failed one, so the waiting one is what starts.
#[test]
fn a_waiting_launch_comes_before_a_failed_one() {
    let kept = kept(waiting(start(), false), failed(forked(), "old", false));
    assert_eq!(kept, Some(KeptLaunch::waiting(start())));
}
