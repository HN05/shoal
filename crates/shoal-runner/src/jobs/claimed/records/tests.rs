use std::time::Duration;

use serde_json::json;
use shoal_curves::{Cpu, FifoUse, Reading};

use super::*;
use shoal_protocol::rank::Tier;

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
            "lower_bound": 12_884_901_888u64,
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
            id: "job-0".into(),
            number: 1,
            repository_id: "repo".into(),
            workspace_id: "ci-0".into(),
            job: next(),
            handle: "attempt-0".to_owned(),
            started_at: UnixTime::from_seconds(1_700_000_000),
            launched_at: Some(UnixTime::from_seconds(1_700_000_010)),
            execution_id: Some("execution-1".into()),
            runner_id: Some(RunnerId::new(77)),
            peak_memory: Some(6_000_000),
            curve: Recording::new(CURVE_STEP),
            usage_recorded: true,
            stop: Some(RunStop::Other),
            oom_killed: true,
            taken: true,
            may_use: None,
            band: None,
        },
        StoredClaim {
            id: "job-1".into(),
            number: 2,
            repository_id: "repo".into(),
            workspace_id: "ci-1".into(),
            job: next(),
            handle: "attempt-1".to_owned(),
            started_at: UnixTime::from_seconds(1_700_000_100),
            launched_at: None,
            execution_id: None,
            runner_id: None,
            peak_memory: None,
            curve: sampled(),
            usage_recorded: false,
            stop: None,
            oom_killed: false,
            taken: false,
            may_use: None,
            band: None,
        },
        StoredClaim {
            id: "job-2".into(),
            number: 3,
            repository_id: "repo".into(),
            workspace_id: "ci-2".into(),
            job: next(),
            handle: "attempt-2".to_owned(),
            started_at: UnixTime::from_seconds(1_700_000_200),
            launched_at: None,
            execution_id: None,
            runner_id: None,
            peak_memory: None,
            curve: Recording::new(CURVE_STEP),
            usage_recorded: false,
            stop: None,
            oom_killed: false,
            taken: false,
            may_use: None,
            band: None,
        },
    ];
    // A run of each other cause Shoal stops one for, of the first job.
    let stops = [RunStop::Protection, RunStop::Displaced, RunStop::LongPause];
    let stopped = stops.into_iter().enumerate().map(|(n, stop)| StoredClaim {
        id: format!("job-{}", n + 3).into(),
        number: n as i64 + 4,
        repository_id: "repo".into(),
        workspace_id: format!("ci-{}", n + 3).into(),
        job: jobs().remove(0),
        handle: format!("attempt-{}", n + 3),
        started_at: UnixTime::from_seconds(1_700_000_300),
        launched_at: None,
        execution_id: None,
        runner_id: None,
        peak_memory: Some(1_000_000),
        curve: Recording::new(CURVE_STEP),
        usage_recorded: false,
        stop: Some(stop),
        oom_killed: false,
        taken: true,
        may_use: None,
        band: None,
    });
    claims.extend(stopped);
    claims.push(StoredClaim {
        id: "job-9".into(),
        number: 10,
        repository_id: "repo".into(),
        workspace_id: "ci-9".into(),
        job: jobs().remove(1),
        handle: "attempt-1".to_owned(),
        started_at: UnixTime::from_seconds(1_700_000_100),
        launched_at: None,
        execution_id: None,
        runner_id: None,
        peak_memory: None,
        curve: read_then_ignored(),
        usage_recorded: false,
        stop: None,
        oom_killed: false,
        taken: false,
        may_use: None,
        band: None,
    });
    claims.extend(admitted_claims());
    claims
}

/// Claims kept since runner migration 23, which keep what admission let
/// their job start with: the room it may use and each shape of band.
fn admitted_claims() -> Vec<StoredClaim> {
    let ranked = |tier| Band::Ranked {
        priority: shoal_protocol::priority::Priority::NORMAL,
        tier,
    };
    let bands = [Band::Unranked, Band::First].into_iter().chain(
        [
            Tier::Conflicting,
            Tier::New,
            Tier::Started,
            Tier::Finishing,
            Tier::Checking,
        ]
        .map(ranked),
    );
    (bands.enumerate())
        .map(|(n, band)| {
            let n = n as i64 + 10;
            StoredClaim {
                id: format!("job-{n}").into(),
                number: n + 1,
                repository_id: "repo".into(),
                workspace_id: format!("ci-{n}").into(),
                job: jobs().remove(1),
                handle: "attempt-1".to_owned(),
                started_at: UnixTime::from_seconds(1_700_000_100),
                launched_at: None,
                execution_id: None,
                runner_id: None,
                peak_memory: None,
                curve: read_then_ignored(),
                usage_recorded: false,
                stop: None,
                oom_killed: false,
                taken: false,
                may_use: (n == 10).then_some(21 << 30),
                band: Some(band),
            }
        })
        .collect()
}

/// A job's curve whose first sample saw a client hold a token, and whose
/// second saw one wait untaken.
fn read_then_ignored() -> Recording {
    let mut recording = Recording::new(CURVE_STEP);
    for (seconds, fifo) in [(10, FifoUse::Read), (20, FifoUse::Ignored)] {
        recording.record(Reading {
            at: Duration::from_secs(seconds),
            memory: 100,
            cpu: None,
            concurrency: Some(2),
            programs: [("rustc".to_owned(), 2)].into(),
            fifo,
        });
    }
    recording
}

/// A job's curve after a sample of it, as a claim keeps it.
fn sampled() -> Recording {
    let mut recording = Recording::new(CURVE_STEP);
    recording.record(Reading {
        at: Duration::from_secs(10),
        memory: 100,
        cpu: Some(Cpu::Cores(1.5)),
        concurrency: Some(4),
        programs: [("rustc".to_owned(), 2)].into(),
        fifo: FifoUse::Unknown,
    });
    recording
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
fn claims_go_in_the_order_they_were_claimed() -> anyhow::Result<()> {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED)?;
    let ids = ["second", "late", "first"];
    let tx = &shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED)?;
    for id in ids {
        shoal_store::test_support::seeds::ready_workspace(tx, "repo", id, id)?;
    }
    // Claimed within one second, so only the order they were claimed in
    // tells them apart.
    for id in ids {
        add(tx, &claimed(id, 1))?;
    }
    let recorded = super::claims(&tx.state());
    let claimed: Vec<_> = recorded.iter().map(|claim| claim.job.id.as_str()).collect();
    assert_eq!(claimed, ids);
    Ok(())
}
