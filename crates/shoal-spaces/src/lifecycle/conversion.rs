//! Removing a workspace's worktree when the workspace becomes a chat, or a
//! CI job's workspace gives way to its task space again: the path every
//! removal takes, committing the space's new kind in place of the
//! workspace's record instead of deleting it.
use super::{ConvertedTo, Removal};
use crate::Spaces;
use crate::daemon::Daemon;
use crate::model::SpaceTask;
use crate::{
    removal::RemovalResult,
    {conversions::pending::ConvertedChat, follow_ups::FollowUps},
};
use anyhow::Result;
use shoal_ids::space_ids::SpaceId;

impl Spaces {
    /// Removes as `shoal rm` does, once a checkpoint keeps HEAD and unsaved
    /// files, keeping the branch and the spaces below.
    pub async fn convert_worktree_to_chat(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        chat: &ConvertedChat,
    ) -> Result<RemovalResult> {
        let removal = Removal::Converted {
            to: ConvertedTo::Chat(chat),
        };
        (self.remove_space(daemon, id, removal).await?).workspace_result()
    }

    /// Removes the worktree of the CI job's workspace `id`, whose claim gave
    /// way before the job started, and gives the space back to the job as
    /// the task space it waits in, with its number and queue entry.
    pub async fn return_job_workspace(&self, daemon: &dyn Daemon, id: &SpaceId) -> Result<()> {
        let removal = Removal::Converted {
            to: ConvertedTo::Task(SpaceTask::CiJob),
        };
        (self.remove_space(daemon, id, removal).await?).workspace_result()?;
        Ok(())
    }

    /// The workspace's removal record gets an ID of its own, since the chat
    /// keeps this one. Returns what follows the replacement.
    pub(super) async fn commit_conversion(
        &self,
        id: &SpaceId,
        to: ConvertedTo<'_>,
    ) -> Result<FollowUps> {
        let (id, records) = (id.to_owned(), self.records.clone());
        match to {
            ConvertedTo::Chat(chat) => {
                let chat = chat.clone();
                self.store
                    .write(move |tx| {
                        super::super::restore::rekey_converted(tx, &id)?;
                        crate::conversions::record::replace_workspace(tx, &*records, &id, &chat)
                    })
                    .await
            }
            ConvertedTo::Task(task) => {
                self.store
                    .write(move |tx| {
                        crate::conversions::record::return_to_task(tx, &*records, &id, task)
                    })
                    .await
            }
        }
    }
}
