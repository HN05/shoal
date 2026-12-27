use super::*;
use crate::queue::state::Measured;
use shoal_protocol::runs::CommandKey;

fn row(id: &str, kind: QueueKind, workspace: Option<&str>) -> QueuedRow {
    QueuedRow {
        id: id.to_owned().into(),
        repository: None,
        kind,
        execution: None,
        workspace: workspace.map(SpaceId::from),
        started_here: true,
        automatic: false,
        job: None,
        mode: None,
        agent: "claude".into(),
        model: None,
        moving: false,
        blocked: false,
        at_once: false,
        queued_at: crate::time::UnixTime::from_seconds(0),
    }
}

fn oneshot(id: &str, work: OneShotWork) -> WaitingOneShot {
    WaitingOneShot {
        id: id.to_owned().into(),
        repository: "repo".into(),
        serving: Some(crate::queue::Serving {
            space: "served".into(),
            queued_after: 0,
        }),
        work,
        weight: None,
        footprint: None,
        runs_for: None,
        requested_at: crate::time::UnixTime::from_seconds(0),
        after_stop: false,
        resume: false,
        profile: None,
    }
}

fn measured(kind: MeasuredKind) -> OneShotWork {
    OneShotWork::Measured(Measured {
        kind,
        estimate: None,
        per_job: None,
        needs: Default::default(),
        exclusive: Vec::new(),
    })
}

fn taker(work: DisplacingWork, space: Option<&str>) -> Taker {
    Taker {
        work,
        space: space.map(SpaceId::from),
    }
}

#[test]
fn each_waiting_entry_names_its_kind_of_work_and_its_space() {
    let queued = [
        row("job", QueueKind::Job, None),
        row("launch", QueueKind::Launch, Some("launched")),
        row("restore", QueueKind::Restore, Some("restored")),
    ];
    let oneshots = [
        oneshot("review", OneShotWork::Review),
        oneshot(
            "test",
            measured(MeasuredKind::Command(CommandKey::Named("test".into()))),
        ),
        oneshot(
            "seed",
            measured(MeasuredKind::SeedBuild {
                space: "task".into(),
                cache: "target".into(),
            }),
        ),
    ];
    let takers = takers(&queued, &oneshots, &[], &[]);
    let expected = [
        ("job", taker(DisplacingWork::CiJob, None)),
        ("launch", taker(DisplacingWork::Agent, Some("launched"))),
        ("restore", taker(DisplacingWork::Agent, Some("restored"))),
        ("review", taker(DisplacingWork::Agent, Some("served"))),
        ("test", taker(DisplacingWork::Command, Some("served"))),
        ("seed", taker(DisplacingWork::SeedBuild, Some("task"))),
    ];
    let expected: HashMap<QueueEntryId, Taker> = (expected.into_iter())
        .map(|(id, taker)| (id.to_owned().into(), taker))
        .collect();
    assert_eq!(takers, expected);
}

fn offer(space: &str, job: Option<shoal_protocol::model::QueuedJob>) -> PooledOffer {
    PooledOffer {
        blocker_revision: 0,
        number: Default::default(),
        rank: None,
        space: space.to_owned().into(),
        name: space.into(),
        repository: None,
        priority: None,
        queued_at: crate::time::UnixTime::from_seconds(0),
        scarcity: 1,
        job,
        blockers: Vec::new(),
        mode: None,
    }
}

#[test]
fn a_pooled_offer_names_a_ci_job_or_else_an_agent_of_its_space() {
    let job = serde_json::from_value(serde_json::json!({
        "job": {"handle": "h", "id": 1, "run": 1, "name": "rust", "labels": ["shoal"]},
        "run": {"url": "https://forge.example/team/repo/actions/runs/1", "workflow": "ci.yml",
            "commit": "abc", "trigger": "other"},
    }))
    .unwrap();
    let pooled = [offer("started", None), offer("ran", Some(job))];
    let takers = takers(&[], &[], &pooled, &[]);
    let named = |space: &str| takers.get(&offer(space, None).entry_id()).cloned();
    assert_eq!(
        named("started"),
        Some(taker(DisplacingWork::Agent, Some("started")))
    );
    assert_eq!(
        named("ran"),
        Some(taker(DisplacingWork::CiJob, Some("ran")))
    );
}

fn claim(space: &str, work: ClaimedWork) -> PoolClaim {
    PoolClaim {
        space: space.to_owned().into(),
        repository: None,
        step: crate::queue::pooled::ClaimStep::Claimed,
        work,
        asked_at_once: false,
    }
}

#[test]
fn a_won_pooled_task_names_its_kind_and_space_under_its_pooled_id() {
    let cost = crate::capacity::JobCost::counted_at(1 << 30);
    let claims = [
        claim("started", ClaimedWork::Start),
        claim("ran", ClaimedWork::Job(cost)),
    ];
    let takers = takers(&[], &[], &[], &claims);
    let named = |space: &str| takers.get(&entry_id(&space.to_owned().into())).cloned();
    assert_eq!(
        named("started"),
        Some(taker(DisplacingWork::Agent, Some("started")))
    );
    assert_eq!(
        named("ran"),
        Some(taker(DisplacingWork::CiJob, Some("ran")))
    );
}
