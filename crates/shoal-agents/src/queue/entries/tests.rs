use crate::queue::state::{Measured, MeasuredKind};
use crate::{stand_in::Fixture, state::QueueKind};

#[tokio::test]
async fn a_waiting_seed_build_is_listed_under_its_task_space() {
    let fixture = Fixture::with_config("[machine.overload.disk]\nenabled = false").await;
    // Any recorded space stands for the task space, whose name the entry
    // takes.
    let space = fixture.workspace("seed build").await;
    let measured = Measured {
        kind: MeasuredKind::SeedBuild(space.id.clone()),
        estimate: None,
        per_job: None,
    };
    let repository = space.repository_id().clone();
    let queue = fixture.agents.agent_queue();
    let _admission = queue.request_measured(&repository, None, measured, false, |_| {});
    let daemon = &*fixture.daemon;
    let entries = fixture.agents.queue_entries(daemon).await.unwrap();
    let [entry] = entries.as_slice() else {
        panic!("one entry waits: {entries:?}");
    };
    assert_eq!(entry.kind, QueueKind::SeedBuild);
    assert_eq!(entry.space_id.as_ref(), Some(&space.id));
    assert_eq!(entry.name, space.name);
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
