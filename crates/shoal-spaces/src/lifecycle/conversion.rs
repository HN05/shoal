//! Removing a workspace's worktree when the workspace becomes a chat, or a
//! CI job's workspace gives way to its task space again: the path every
//! removal takes, committing the space's new kind in place of the
//! workspace's record instead of deleting it.
use super::{Chat, ConvertedTo, Removal};
use crate::Spaces;
use crate::daemon::Daemon;
use crate::model::{Space, SpaceTask};
use crate::notifications::AlertKind;
use crate::{
    removal::RemovalResult,
    {conversions::pending::ConvertedChat, follow_ups::FollowUps},
};
use anyhow::Result;
use shoal_daemon_base::alerts::{About, NewAlert};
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
            to: ConvertedTo::Chat(Chat {
                mode: &chat.mode,
                narrowing: chat.narrowing,
                restart: Some(&chat.execution),
            }),
        };
        (self.remove_space(daemon, id, removal).await?).workspace_result()
    }

    /// Removes the worktree of the workspace `id`, whose agent never ran,
    /// for every space, as `shoal rm` does once a checkpoint keeps HEAD and
    /// unsaved files, keeping the branch and the spaces below. The space
    /// becomes `chat`, which starts no agent.
    pub async fn remove_worktree_of_agentless(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        chat: Chat<'_>,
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

    /// Tells the coordinator above `space` that its worktree went, so
    /// nobody resumes the space expecting its agent there.
    pub(super) async fn tell_worktree_removed(&self, daemon: &dyn Daemon, space: &Space) {
        let (Some(parent), Some(worktree)) = (&space.parent, space.worktree()) else {
            return;
        };
        let coordination = daemon.coordination();
        let party = match coordination
            .party_from(daemon.coordination_daemon(), &parent.id)
            .await
        {
            Ok(party) => party,
            Err(error) => {
                crate::log!("coordinator above {} not found: {error:#}", space.id);
                return;
            }
        };
        let message = format!(
            "Shoal removed worktree {} of {} for every space. The space works in the repository checkout from now on.",
            worktree.number, space.name
        );
        let about = About::space(&space.name, &space.id);
        let alert = NewAlert::shoal(AlertKind::WorktreeRemoved, about, message);
        let sent = coordination.alert_receiver(daemon.coordination_daemon(), party, alert);
        if let Err(error) = sent.await {
            crate::log!("removed worktree of {} not told: {error:#}", space.id);
        }
    }

    /// Returns what follows the replacement.
    pub(super) async fn commit_conversion(
        &self,
        id: &SpaceId,
        to: ConvertedTo<'_>,
    ) -> Result<FollowUps> {
        let (id, records) = (id.to_owned(), self.records.clone());
        match to {
            ConvertedTo::Chat(chat) => {
                let (mode, narrowing) = (chat.mode.clone(), chat.narrowing);
                let restart = chat.restart.cloned();
                self.store
                    .write(move |tx| {
                        let chat = super::Chat {
                            mode: &mode,
                            narrowing,
                            restart: restart.as_ref(),
                        };
                        crate::conversions::record::replace_workspace(tx, &*records, &id, chat)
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
