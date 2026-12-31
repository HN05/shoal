use anyhow::{Result, ensure};

use super::{blockers, store};
use crate::Agents;
use crate::follow_ups::FollowUps;
use crate::state::QueueKind;
use shoal_ids::{queue_entry_ids::QueueEntryId, space_ids::SpaceId};

impl Agents {
    /// Refuses while a launch already holds the chat's agent. Admission may
    /// then take a launch kept for this.
    pub async fn attach_chat(
        &self,
        daemon: &dyn crate::daemon::Daemon,
        id: &QueueEntryId,
        chat: &SpaceId,
    ) -> Result<()> {
        let attached = self.attach_chat_row(id, chat).await;
        self.agent_queue.end_attach_keep(id);
        self.follow_up(daemon, FollowUps::wake_queue()).await;
        self.follow_up(daemon, attached?).await;
        Ok(())
    }

    async fn attach_chat_row(&self, id: &QueueEntryId, chat: &SpaceId) -> Result<FollowUps> {
        let _gate = self.claim_admission().await?;
        let records = self.records.clone();
        let (id, chat) = (id.to_owned(), chat.to_owned());
        self.store
            .write(move |tx| {
                ensure!(
                    !store::queues_launch_in(&tx.state(), &chat),
                    "space {chat} has an agent waiting in the agent queue"
                );
                let attached =
                    shoal_store::agent_queue::get(&tx.state(), &id).is_some_and(|entry| {
                        entry.kind() == QueueKind::Launch && entry.space_id.is_none()
                    });
                ensure!(
                    attached,
                    "queue entry no longer starts or waits, or starts its agent in another space"
                );
                store::record::update_row(tx, &id, |entry| entry.space_id = Some(chat.clone()));
                blockers::replace_launch(tx, &id, &chat);
                records.spaces().opened_chat(tx, id.as_str(), &chat);
                super::failures::replace(tx, &chat);
                Ok(FollowUps::settle(&chat))
            })
            .await
    }
}

#[cfg(test)]
mod tests;
