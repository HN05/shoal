use super::*;

fn queued() -> Vec<StoredQueued> {
    let entry = || {
        StoredEntry::new(
            "fix-login".into(),
            "claude".into(),
            UnixTime::from_seconds(1_795_721_037),
        )
    };
    let full_entry = StoredEntry {
        mode: Some("worker".into()),
        issue_title: Some("Fix the login".into()),
        seen_at: Some(UnixTime::from_seconds(1_795_721_040)),
        starts_at_once: true,
        asked_at_once: true,
        cause: Some(EndCause::Pressure {
            load: shoal_protocol::agent_ends::Load::Memory,
            reading: None,
        }),
        between_turns: true,
        ..entry()
    };
    let mut queued: Vec<StoredQueued> = (super::super::plans::tests::plans().into_iter())
        .map(|plan| {
            StoredQueued::Launch(Box::new(LaunchEntry {
                entry: entry(),
                plan,
                env: BTreeMap::new(),
                narrowing: BTreeMap::new(),
                assignment_blockers: Vec::new(),
                issue_labels: Vec::new(),
                source: None,
                priority: None,
            }))
        })
        .collect();
    queued.push(StoredQueued::Launch(Box::new(LaunchEntry {
        entry: full_entry.clone(),
        plan: super::super::plans::tests::plans().remove(0),
        env: [("TERM".to_owned(), "xterm".to_owned())].into(),
        narrowing: [
            ("control_any_space".to_owned(), "propose".to_owned()),
            ("merge".to_owned(), "direct".to_owned()),
        ]
        .into(),
        assignment_blockers: vec![vec!["https://forge.example/team/repo/issues/7".into()]],
        issue_labels: vec!["bug".into()],
        source: Some(StoredSource::Trigger {
            name: "nightly".into(),
            firing: "nightly".into(),
        }),
        priority: Some(Priority::URGENT),
    })));
    queued.push(StoredQueued::Launch(Box::new(LaunchEntry {
        entry: entry(),
        plan: super::super::plans::tests::plans().remove(0),
        env: BTreeMap::new(),
        narrowing: BTreeMap::new(),
        assignment_blockers: Vec::new(),
        issue_labels: Vec::new(),
        source: Some(StoredSource::Manual),
        priority: None,
    })));
    queued.push(StoredQueued::Restore(RestoreEntry {
        entry: full_entry,
        env: Some([("TERM".to_owned(), "xterm".to_owned())].into()),
        automatic: true,
    }));
    queued.push(StoredQueued::Restore(RestoreEntry {
        entry: entry(),
        env: None,
        automatic: false,
    }));
    queued.push(StoredQueued::Job(JobEntry { entry: entry() }));
    queued.extend(
        (super::super::plans::tests::ranked_plans().into_iter()).map(|plan| {
            StoredQueued::Launch(Box::new(LaunchEntry {
                entry: entry(),
                plan,
                env: BTreeMap::new(),
                narrowing: BTreeMap::new(),
                assignment_blockers: Vec::new(),
                issue_labels: Vec::new(),
                source: None,
                priority: None,
            }))
        }),
    );
    queued.extend(
        shoal_protocol::test_support::end_causes::samples()
            .into_iter()
            .map(|cause| {
                StoredQueued::Restore(RestoreEntry {
                    entry: StoredEntry {
                        cause: Some(cause),
                        ..entry()
                    },
                    env: Some(BTreeMap::new()),
                    automatic: true,
                })
            }),
    );
    queued
}

/// The restore of an unreported cause has its own name, since the sample gained
/// it later.
pub(super) fn samples() -> Vec<StoredQueuedEntry> {
    let queued = queued();
    let causes = shoal_protocol::test_support::end_causes::samples().len();
    let rest = queued.len() - causes;
    let mut numbered = (0..).map(|at| format!("cause-{at}"));
    let ids = (0..rest).map(|at| format!("entry-{at}"));
    let ids = ids.chain(
        (queued[rest..].iter()).map(|queued| match &queued.entry().cause {
            Some(EndCause::Unreported) => "unreported".to_owned(),
            _ => numbered.next().unwrap(),
        }),
    );
    let ids: Vec<String> = ids.collect();
    (ids.into_iter().zip(queued))
        .map(|(id, queued)| StoredQueuedEntry {
            entry_id: id.into(),
            queued,
        })
        .collect()
}
