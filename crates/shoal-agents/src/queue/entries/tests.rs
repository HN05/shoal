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
