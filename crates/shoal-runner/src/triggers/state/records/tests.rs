use serde_json::json;
use shoal_protocol::test_support;

use super::*;

/// Queued runs' launches as their records keep them, which take every part
/// of their shape.
fn waiting() -> Vec<Waiting> {
    let keys = [Some("issue-12".to_owned()), None].into_iter().cycle();
    (test_support::launches().into_iter().zip(keys))
        .map(|(launch, key)| Waiting { launch, key })
        .collect()
}

pub(super) fn states() -> Vec<StoredState> {
    let states = json!([
        {"scope": "global", "name": "nightly", "created_at": 1_700_000_000,
            "counted_from": 1_700_000_600, "last_fired_at": 1_700_000_300},
        {"scope": "global", "name": "weekly", "paused": true, "created_at": 1_700_000_000,
            "counted_from": 1_700_000_000},
    ]);
    serde_json::from_value(states).unwrap()
}

pub(super) fn runs() -> Vec<StoredRun> {
    let runs = json!([
        {"id": 1, "scope": "global", "name": "nightly", "origin": "source",
            "outcome": "started", "at": 1_700_000_100, "queue_entry": "entry-1"},
        {"id": 2, "scope": "global", "name": "nightly", "origin": "manual",
            "outcome": "skipped", "at": 1_700_000_200,
            "reason": "a run of the trigger still works"},
        {"id": 3, "scope": "global", "name": "unowned", "origin": "source",
            "outcome": "started", "at": 1_700_000_000, "space_id": "space-1",
            "item": "https://forge.example/team/repo/issues/12"},
        {"id": 13, "scope": "global", "name": "review", "origin": "source",
            "outcome": "continued", "at": 1_700_000_300, "space_id": "space-1",
            "item": "https://forge.example/team/repo/pulls/7"},
        {"id": 14, "scope": "global", "name": "review", "origin": "source",
            "outcome": "duplicate", "at": 1_700_000_400,
            "item": "https://forge.example/team/repo/pulls/7"},
        {"id": 15, "scope": "global", "name": "review", "origin": "manual",
            "outcome": "failed", "at": 1_700_000_500, "reason": "the launch failed"},
    ]);
    let mut runs: Vec<StoredRun> = serde_json::from_value(runs).unwrap();
    for (at, waiting) in waiting().into_iter().enumerate() {
        let queued = TriggerRun {
            at: UnixTime::from_seconds(at as i64),
            origin: RunOrigin::Source,
            outcome: RunOutcome::Queued,
            reason: None,
            space_id: Some(SpaceId::from("work")),
            queue_entry: None,
            item: None,
        };
        let name = format!("trigger-{at}");
        let pending = Pending {
            waiting: Some(waiting),
            firing: None,
        };
        runs.push(StoredRun::of(
            at as i64 + 4,
            ("global", &name),
            &queued,
            pending,
        ));
    }
    runs.push(launching());
    runs.push(labelled());
    runs.extend(with_agent_settings());
    runs.extend(in_existing_worktrees());
    runs
}

fn launching() -> StoredRun {
    let run = TriggerRun {
        at: UnixTime::from_seconds(1_700_000_600),
        origin: RunOrigin::Source,
        outcome: RunOutcome::Launching,
        reason: None,
        space_id: None,
        queue_entry: None,
        item: Some("https://forge.example/team/repo/pulls/7".parse().unwrap()),
    };
    let waiting = Waiting {
        launch: serde_json::from_value(json!({"mode": "review", "pr": {"named": "7"}})).unwrap(),
        key: None,
    };
    let pending = Pending {
        waiting: Some(waiting),
        firing: Some("review-firing".into()),
    };
    StoredRun::of(16, ("global", "review"), &run, pending)
}

fn labelled() -> StoredRun {
    let run = TriggerRun {
        at: UnixTime::from_seconds(1_700_000_700),
        origin: RunOrigin::Source,
        outcome: RunOutcome::Launching,
        reason: None,
        space_id: None,
        queue_entry: None,
        item: None,
    };
    let launch = json!({"item_labels": ["needs-plan"]});
    let waiting = Waiting {
        launch: serde_json::from_value(launch).unwrap(),
        key: None,
    };
    let pending = Pending {
        waiting: Some(waiting),
        firing: None,
    };
    StoredRun::of(17, ("global", "triage"), &run, pending)
}

/// Launches that give their space each of the agent settings a start may
/// give.
fn with_agent_settings() -> impl Iterator<Item = StoredRun> {
    let run = TriggerRun {
        at: UnixTime::from_seconds(1_700_000_800),
        origin: RunOrigin::Source,
        outcome: RunOutcome::Launching,
        reason: None,
        space_id: None,
        queue_entry: None,
        item: None,
    };
    let settings = test_support::agent_tiers::settings().into_iter();
    settings.enumerate().map(move |(index, settings)| {
        let launch = json!({"agent_settings": settings});
        let waiting = Waiting {
            launch: serde_json::from_value(launch).unwrap(),
            key: None,
        };
        let pending = Pending {
            waiting: Some(waiting),
            firing: None,
        };
        let name = format!("tiered-{index}");
        StoredRun::of(18 + index as i64, ("global", &name), &run, pending)
    })
}

/// Launches that read and write a worktree by each of its selectors.
fn in_existing_worktrees() -> impl Iterator<Item = StoredRun> {
    let run = TriggerRun {
        at: UnixTime::from_seconds(1_700_000_900),
        origin: RunOrigin::Source,
        outcome: RunOutcome::Launching,
        reason: None,
        space_id: None,
        queue_entry: None,
        item: None,
    };
    let selectors = [json!({"number": 7}), json!({"id": "fix"})];
    (24..).zip(selectors).map(move |(id, worktree)| {
        let launch = json!({"read_worktrees": [worktree], "write": worktree});
        let waiting = Waiting {
            launch: serde_json::from_value(launch).unwrap(),
            key: None,
        };
        let pending = Pending {
            waiting: Some(waiting),
            firing: None,
        };
        StoredRun::of(id, ("global", "worktrees"), &run, pending)
    })
}

pub(super) fn keys() -> Vec<StoredKey> {
    let keys = json!([
        {"scope": "global", "name": "nightly", "key": "issue-12", "expires_at": 1_700_003_600},
    ]);
    serde_json::from_value(keys).unwrap()
}

pub(super) fn subjects() -> Vec<StoredSubject> {
    let subjects = json!([
        {"scope": "global", "name": "review", "subject": "forge.example/team/repo#12",
            "space_id": "space-1"},
    ]);
    serde_json::from_value(subjects).unwrap()
}
