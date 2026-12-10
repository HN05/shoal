use super::*;

/// Queue entries as their records keep them, which take every part of their
/// shape: a launch of each plan, with and without what a launch may leave
/// out, restores the daemon starts and those a waiting wrapper carries out,
/// and a job.
pub(super) fn queued() -> Vec<StoredQueued> {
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
        cause: Some(EndCause::Pressure {
            load: shoal_protocol::agent_ends::Load::Memory,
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
        issue_labels: Vec::new(),
        source: Some(StoredSource::Manual),
        priority: None,
    })));
    queued.push(StoredQueued::Restore(RestoreEntry {
        entry: full_entry,
        env: Some([("TERM".to_owned(), "xterm".to_owned())].into()),
        automatic: true,
        by_user: false,
    }));
    queued.push(StoredQueued::Restore(RestoreEntry {
        entry: entry(),
        env: None,
        automatic: false,
        by_user: true,
    }));
    queued.push(StoredQueued::Job(JobEntry { entry: entry() }));
    // A restore Shoal queued on its own for an agent of each cause.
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
                    by_user: false,
                })
            }),
    );
    queued
}
