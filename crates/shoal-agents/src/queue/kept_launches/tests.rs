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

fn waiting(start: QueuedStart, blockers: Vec<Waited>) -> Option<Waiting> {
    Some(Waiting {
        start,
        blockers,
        assignment_blockers: Vec::new(),
        priority: None,
    })
}

fn waited(kind: BlockerKind, target: &str) -> Waited {
    Waited {
        kind,
        target: target.to_owned(),
    }
}

const ISSUE: &str = "https://forge.example/team/repo/issues/3";
const PR: &str = "https://forge.example/team/repo/pulls/4";
const RUN: &str = "https://forge.example/team/repo/actions/runs/6";

fn item(url: &str) -> LaunchBlocker {
    LaunchBlocker::Item(url.parse().unwrap())
}

fn failed(start: QueuedStart, error: &str, set_aside: bool) -> Option<Failed> {
    Some(Failed {
        start,
        error: error.to_owned(),
        set_aside,
        blockers: Vec::new(),
        assignment_blockers: Vec::new(),
        priority: None,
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
    let kept = kept(waiting(start(), Vec::new()), None);
    assert_eq!(kept, Some(KeptLaunch::waiting(start())));
}

/// A waiting launch keeps the issues, PRs and CI runs it waits for, by
/// their URLs, so its resume waits for them again.
#[test]
fn a_waiting_launch_keeps_its_blockers_and_priority() {
    let blockers = vec![
        waited(BlockerKind::Issue, ISSUE),
        waited(BlockerKind::Pr, PR),
        waited(BlockerKind::CiRun, RUN),
    ];
    let waiting = Waiting {
        start: start(),
        blockers,
        assignment_blockers: vec![vec![ISSUE.into()], vec![PR.into()]],
        priority: Some(Priority::URGENT),
    };
    let kept = kept(Some(waiting), None).unwrap();
    let expected = vec![item(ISSUE), item(PR), item(RUN)];
    assert_eq!(kept.assignment_blockers, [vec![ISSUE], vec![PR]]);
    assert_eq!(kept.blockers, expected);
    assert_eq!(kept.priority, Some(Priority::URGENT));
    assert_eq!(kept.failed, None);
}

/// What a waiting launch waits for stays with this machine's queue, so the
/// launch is kept failed with why, with the blockers that can go.
#[test]
fn a_waiting_launch_whose_wait_stays_behind_is_kept_failed() {
    let issue = waited(BlockerKind::Issue, ISSUE);
    for stays in [
        waited(BlockerKind::Issue, "invalid"),
        waited(BlockerKind::Launch, "queued-agent"),
    ] {
        let blockers = vec![stays, issue.clone()];
        let held = kept(waiting(start(), blockers), None).unwrap();
        assert_eq!(held.failed.as_deref(), Some(HELD));
        assert_eq!(held.blockers, [item(ISSUE)]);
    }
    let in_terminal = kept(waiting(here(), Vec::new()), None);
    assert_eq!(failure(in_terminal), Some(Some(HERE.to_owned())));
    let forking = kept(waiting(forked(), Vec::new()), None);
    assert_eq!(failure(forking), Some(Some(FORK.to_owned())));
}

/// A launch set aside with blockers keeps them and its priority, so each
/// later package of its space carries them on.
#[test]
fn a_launch_set_aside_keeps_its_blockers_and_priority() {
    let blockers = vec![item(PR)];
    let set_aside = Failed {
        blockers: blockers.clone(),
        priority: Some(Priority::URGENT),
        ..failed(start(), "set aside", true).unwrap()
    };
    let kept = kept(None, Some(set_aside)).unwrap();
    assert_eq!(kept.blockers, blockers);
    assert_eq!(kept.priority, Some(Priority::URGENT));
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
    let kept = kept(waiting(start(), Vec::new()), failed(forked(), "old", false));
    assert_eq!(kept, Some(KeptLaunch::waiting(start())));
}
