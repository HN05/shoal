use super::*;
use crate::{queue::store::seeds, stand_in::Fixture};
use shoal_store::agent_queue::EntryState;

#[tokio::test]
async fn attaching_a_waiting_launch_settles_the_chat_once() -> Result<()> {
    let f = Fixture::new().await;
    let chat = f.stopped_chat("attached", "chat", None).await;
    let entry = seeds::QueueEntry::new("waiting", QueueKind::Launch, EntryState::Queued);
    let id = entry.id.clone();
    f.agents
        .store
        .write(move |tx| seeds::queue_entry(tx, &entry))
        .await?;
    assert_eq!(
        f.agents.attach_chat_row(&id, &chat).await?,
        FollowUps::settle(&chat)
    );
    f.agents.attach_chat_row(&id, &chat).await.unwrap_err();
    Ok(())
}
