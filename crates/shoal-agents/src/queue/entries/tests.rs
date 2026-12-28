use crate::queue::state::{Measured, MeasuredKind};
use crate::{stand_in::Fixture, state::QueueKind};

#[tokio::test]
async fn a_waiting_seed_build_is_listed_under_its_task_space() {
    let fixture = Fixture::with_config("[machine.overload.disk]\nenabled = false").await;
    // Any recorded space stands for the task space, whose name the entry
    // takes.
    let space = fixture.workspace("seed build").await;
    let measured = Measured {
        kind: MeasuredKind::SeedBuild {
            space: space.id.clone(),
            cache: "target".into(),
        },
        estimate: None,
        per_job: None,
        needs: Default::default(),
        exclusive: Vec::new(),
    };
    let repository = space.repository_id().clone();
    let queue = fixture.agents.agent_queue();
    let admission = queue.request_measured(&repository, None, measured, false, |_| {});
    let daemon = &*fixture.daemon;
    let entries = fixture.agents.queue_entries(daemon).await.unwrap();
    let [entry] = entries.as_slice() else {
        panic!("one entry waits: {entries:?}");
    };
    assert_eq!(entry.kind, QueueKind::SeedBuild);
    assert_eq!(entry.space_id.as_ref(), Some(&space.id));
    assert_eq!(entry.name, space.name);

    admission.admit_now();
    let running =
        || super::measured::running(&fixture.agents.store.state(), queue.running_oneshots());
    assert!(!running()[0].has_process);
    admission.runs_as(Some(crate::queue::state::RunProcesses::Group(42)));
    assert!(
        running()[0].has_process,
        "even before the first memory sample"
    );
    admission.runs_as(None);
    assert!(!running()[0].has_process);
    drop(admission);
    assert!(running().is_empty());
}

#[tokio::test]
async fn attaching_a_starting_launch_settles_its_workspace() -> anyhow::Result<()> {
    use crate::{follow_ups::FollowUps, queue::store::seeds};
    use shoal_store::agent_queue::EntryState;
    let f = Fixture::new().await;
    let workspace = f.workspace("started").await;
    let mut entry = seeds::QueueEntry::new("start", QueueKind::Launch, EntryState::Starting);
    entry.space = Some(workspace.id.clone());
    let id = entry.id.clone();
    f.agents
        .store
        .write(move |tx| seeds::queue_entry(tx, &entry))
        .await?;
    let expected = FollowUps::settle(&workspace.id);
    assert_eq!(f.agents.attach_workspace(&id, workspace).await?, expected);
    Ok(())
}

#[tokio::test]
async fn the_job_entries_are_those_of_ci_jobs_alone() -> anyhow::Result<()> {
    use crate::queue::store::seeds;
    use shoal_store::agent_queue::EntryState;
    let f = Fixture::new().await;
    let task = f.workspace("task").await;
    let served = f.workspace("served").await;
    let launch = seeds::QueueEntry::new("launch", QueueKind::Launch, EntryState::Queued);
    let mut job = seeds::QueueEntry::new("job", QueueKind::Job, EntryState::Starting);
    job.space = Some(task.id.clone());
    job.job = Some(serde_json::from_value(serde_json::json!({
        "job": {"handle": "h", "id": 1, "run": 1, "name": "rust", "labels": ["shoal"]},
        "run": {"url": "https://forge.example/team/repo/actions/runs/1", "commit": "abc",
            "trigger": "other"},
        "space_ids": [&served.id],
    }))?);
    (f.agents.store)
        .write(move |tx| {
            seeds::queue_entry(tx, &launch)?;
            seeds::queue_entry(tx, &job)
        })
        .await?;
    let entries = f.agents.job_entries()?;
    let [entry] = entries.as_slice() else {
        panic!("one job is queued: {entries:?}");
    };
    assert_eq!(entry.space(), Some(&task.id));
    let job = entry.job.as_ref().expect("the entry's job");
    assert_eq!(job.space_ids, [served.id]);
    Ok(())
}

/// A waiting entry of `kind` in the space `space` that waits as `wait` says.
fn waiting(id: &str, kind: &str, space: &str, wait: &str) -> crate::model::QueueEntry {
    serde_json::from_value(serde_json::json!({
        "id": id, "kind": kind, "repository_id": "repo", "name": id,
        "agent": "claude", "issue_title": null, "state": "queued",
        "position": null, "created_at": 0, "space_id": space,
        "wait": {"state": wait},
    }))
    .expect("a queue entry")
}

#[test]
fn waiting_entries_are_numbered_past_restores_that_wait_for_updates() {
    let mut entries = [
        waiting("restore", "restore", "idle", "waits_for_update"),
        waiting("tests", "command", "idle", "next"),
        waiting("launch", "launch", "other", "next"),
    ];
    super::number_waiting(&mut entries);
    let positions: Vec<_> = (entries.iter())
        .map(|entry| (entry.id.to_string(), entry.position))
        .collect();
    assert_eq!(
        positions,
        [
            ("restore".into(), None),
            ("tests".into(), Some(1)),
            ("launch".into(), Some(2))
        ]
    );
}
