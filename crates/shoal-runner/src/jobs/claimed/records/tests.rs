use serde_json::json;

use super::*;

/// Jobs as rows keep them, which take every part of their shape.
fn jobs() -> Vec<StoredJob> {
    serde_json::from_value(json!([
        {
            "job": {"id": 7, "run": 3, "name": "rust", "labels": ["shoal"]},
            "run": {"url": "https://forge.example/team/repo/actions/runs/3", "workflow": "ci.yml",
                "commit": "abc", "trigger": {"pull": {"number": 12}},
                "reference": "refs/pull/12/head"},
            "space_ids": ["work"],
            "default_branch": true,
        },
        {
            "job": {"id": 8, "run": 4, "name": "docs", "labels": []},
            "run": {"url": "https://forge.example/team/repo/actions/runs/4", "commit": "def",
                "trigger": {"branch": "main"}},
        },
        {
            "job": {"id": 9, "run": 5, "name": "release", "labels": ["shoal", "large"]},
            "run": {"url": "https://forge.example/team/repo/actions/runs/5", "commit": "fed",
                "trigger": "other"},
        },
    ]))
    .unwrap()
}

pub(super) fn claims() -> Vec<StoredClaim> {
    let mut queued = jobs().into_iter();
    let mut next = || queued.next().unwrap();
    let mut claims = vec![
        StoredClaim {
            job: next(),
            handle: "attempt-0".to_owned(),
            started_at: UnixTime::from_seconds(1_700_000_000),
            launched_at: Some(UnixTime::from_seconds(1_700_000_010)),
            execution_id: Some("execution-1".into()),
            runner_id: Some(RunnerId::new(77)),
            peak_memory: Some(6_000_000),
            usage_recorded: true,
            stop: Some(RunStop::Other),
            oom_killed: true,
            taken: true,
        },
        StoredClaim {
            job: next(),
            handle: "attempt-1".to_owned(),
            started_at: UnixTime::from_seconds(1_700_000_100),
            launched_at: None,
            execution_id: None,
            runner_id: None,
            peak_memory: None,
            usage_recorded: false,
            stop: None,
            oom_killed: false,
            taken: false,
        },
        StoredClaim {
            job: next(),
            handle: "attempt-2".to_owned(),
            started_at: UnixTime::from_seconds(1_700_000_200),
            launched_at: None,
            execution_id: None,
            runner_id: None,
            peak_memory: None,
            usage_recorded: false,
            stop: None,
            oom_killed: false,
            taken: false,
        },
    ];
    // A run of each other cause Shoal stops one for, of the first job.
    let stops = [RunStop::Protection, RunStop::Displaced, RunStop::LongPause];
    let stopped = stops.into_iter().enumerate().map(|(n, stop)| StoredClaim {
        job: jobs().remove(0),
        handle: format!("attempt-{}", n + 3),
        started_at: UnixTime::from_seconds(1_700_000_300),
        launched_at: None,
        execution_id: None,
        runner_id: None,
        peak_memory: Some(1_000_000),
        usage_recorded: false,
        stop: Some(stop),
        oom_killed: false,
        taken: true,
    });
    claims.extend(stopped);
    claims
}

fn claimed(id: &str, started_at: i64) -> Claim {
    let job = ClaimedJob {
        id: id.into(),
        repository_id: "repo".into(),
        workspace_id: id.into(),
        execution_id: None,
        launched_at: None,
        job: jobs().remove(0).into_job("attempt".to_owned()),
        runner_id: None,
        taken: false,
    };
    Claim::new(job, UnixTime::from_seconds(started_at))
}

#[test]
fn claims_go_in_the_order_they_were_claimed_and_ties_keep_their_rows_order() {
    let mut claims = vec![
        claimed("late", 2),
        claimed("first", 1),
        claimed("second", 1),
    ];
    in_claim_order(&mut claims);
    let ids: Vec<_> = claims.iter().map(|claim| claim.job.id.as_str()).collect();
    assert_eq!(ids, ["first", "second", "late"]);
}
