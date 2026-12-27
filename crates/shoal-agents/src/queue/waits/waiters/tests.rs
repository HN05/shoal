use shoal_protocol::time::UnixTime;

use super::*;

#[test]
fn an_unnamed_wait_is_the_update_or_readings_it_waits_for_else_other() {
    let restore = |wake| Work::Restore {
        holds_slot: false,
        wake,
    };
    let stopped = Work::Measured {
        expected: Some(0),
        footprint: None,
        runs_for: None,
        after_stop: true,
    };
    let cases = [
        (
            restore(Wake::Update { due: false }),
            true,
            WaitReason::Update,
        ),
        (restore(Wake::Update { due: true }), true, WaitReason::Other),
        (stopped, false, WaitReason::Recovery),
        (stopped, true, WaitReason::Other),
        (Work::Launch { at_once: false }, false, WaitReason::Other),
    ];
    for (work, recovered, reason) in cases {
        assert_eq!(unnamed_wait(work, recovered), reason, "{work:?}");
    }
}

/// A waiting command or seed build `id` of `kind`, serving the space
/// `work`.
fn measured(id: &str, kind: MeasuredKind) -> WaitingOneShot {
    WaitingOneShot {
        id: id.to_owned().into(),
        repository: "repo".into(),
        serving: Some(crate::queue::Serving {
            space: "work".into(),
            queued_after: 0,
        }),
        work: OneShotWork::Measured(crate::queue::state::Measured {
            kind,
            estimate: None,
            per_job: None,
            needs: Default::default(),
            exclusive: Vec::new(),
        }),
        weight: None,
        footprint: None,
        runs_for: None,
        requested_at: UnixTime::from_seconds(10),
        after_stop: false,
        resume: false,
        profile: None,
    }
}

#[test]
fn a_seed_build_records_its_task_space_and_a_command_the_space_it_serves() {
    let key = shoal_protocol::runs::CommandKey::Named("test".into());
    let oneshots = [
        measured(
            "seed",
            MeasuredKind::SeedBuild {
                space: "task".into(),
                cache: "target".into(),
            },
        ),
        measured("command", MeasuredKind::Command(key.clone())),
    ];

    let waiters = waiters(&[], &oneshots, &Light::default(), &HashSet::new());

    let recorded = |id: &str| {
        let waiter = &waiters[&QueueEntryId::from(id.to_owned())];
        (waiter.kind, waiter.space.clone(), waiter.run.clone())
    };
    assert_eq!(
        recorded("command"),
        (
            WaitKind::Command,
            Some("work".into()),
            Some(RunKey::Command(key))
        )
    );
    assert_eq!(
        recorded("seed"),
        (
            WaitKind::SeedBuild,
            Some("task".into()),
            Some(RunKey::SeedBuild {
                cache: "target".into()
            })
        )
    );
}

/// A launch waiting in the queue for the space `space`.
fn launch(id: &str, space: &str) -> QueuedRow {
    QueuedRow {
        id: id.to_owned().into(),
        repository: None,
        kind: QueueKind::Launch,
        execution: None,
        workspace: Some(space.into()),
        started_here: true,
        automatic: false,
        job: None,
        mode: None,
        agent: "claude".into(),
        model: None,
        moving: false,
        blocked: false,
        at_once: true,
        queued_at: UnixTime::from_seconds(10),
    }
}

#[test]
fn only_the_launch_of_a_space_claimed_from_the_pool_records_it_as_pooled() {
    let queued = [launch("claimed", "pooled"), launch("own", "local")];
    let pooled = HashSet::from([SpaceId::from("pooled")]);

    let waiters = waiters(&queued, &[], &Light::default(), &pooled);

    let pooled = |id: &str| waiters[&QueueEntryId::from(id.to_owned())].pooled;
    assert!(pooled("claimed"));
    assert!(!pooled("own"));
}
