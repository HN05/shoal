use super::*;

#[test]
fn an_unnamed_wait_is_the_update_or_readings_it_waits_for_else_other() {
    let restore = |wake| Work::Restore {
        holds_slot: false,
        wake,
        by_user: false,
    };
    let stopped = Work::Measured {
        expected: Some(0),
        whole: Some(0),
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
        }),
        weight: None,
        footprint: None,
        runs_for: None,
        requested_at: shoal_protocol::time::UnixTime::from_seconds(10),
        after_stop: false,
        resume: false,
    }
}

#[test]
fn a_seed_build_records_its_task_space_and_a_command_the_space_it_serves() {
    let key = shoal_protocol::runs::CommandKey::Named("test".into());
    let oneshots = [
        measured("seed", MeasuredKind::SeedBuild("task".into())),
        measured("command", MeasuredKind::Command(key.clone())),
    ];

    let waiters = waiters(&[], &oneshots, &Light::default());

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
            Some(RunKey::SeedBuild)
        )
    );
}
