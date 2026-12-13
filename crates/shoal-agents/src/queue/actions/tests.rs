use super::*;
use crate::{queue::store::seeds, stand_in::Fixture};
use shoal_store::agent_queue::EntryState;

#[tokio::test]
async fn cancelling_all_launches_settles_once_only_when_something_changed() -> Result<()> {
    let f = Fixture::new().await;
    let space = f.workspace("cancel").await.id;
    f.agents
        .store
        .write(move |tx| {
            for (id, state) in [
                ("waiting", EntryState::Queued),
                ("started", EntryState::Starting),
            ] {
                let mut entry = seeds::QueueEntry::new(id, QueueKind::Launch, state);
                entry.space = Some(space.clone());
                seeds::queue_entry(tx, &entry)?;
            }
            let (entries, effects) = delete_launches(tx, &space)?;
            assert_eq!(entries.len(), 2);
            assert_eq!(effects, FollowUps::settle(&space));
            let (entries, effects) = delete_launches(tx, &space)?;
            assert!(entries.is_empty(), "{entries:?}");
            assert_eq!(effects, FollowUps::default());
            Ok(())
        })
        .await
}
