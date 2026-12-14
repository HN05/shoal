use anyhow::{Context, Result};
use shoal_core::subject::Subject;
use shoal_daemon_base::log;
use shoal_forge::{activity::view::ViewRequests, ci::checks::CheckRequests};
use shoal_forge_types::{
    items::reference::ItemRef,
    updates::{Update, UpdateKind},
};
use shoal_ids::space_ids::SpaceId;
use shoal_store::{
    agent_queue::{self, Starts},
    tree::OwnAgents,
};

use crate::{
    Links,
    daemon::Daemon,
    follow_ups::{FollowUp, FollowUps},
    wait::changes::queue_update,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    Existing,
    Created,
}

impl Origin {
    pub(crate) fn follow_ups(self, id: &SpaceId, items: Vec<ItemRef>, new: bool) -> FollowUps {
        if items.is_empty() {
            return FollowUps::default();
        }
        let start = FollowUp::StartWatches(id.clone(), items.clone());
        let mut calls = FollowUps::call(start);
        if new && self == Self::Existing {
            for item in items {
                calls = calls.then(FollowUp::DeliverAssignment(id.clone(), item));
            }
        }
        calls
    }
}

impl Links {
    pub(crate) async fn deliver_assignment(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        item: &ItemRef,
    ) {
        if let Err(error) = self.queue_assignment(daemon, id, item).await {
            log!("cannot deliver {item} to {id}: {error:#}");
        }
    }

    async fn queue_assignment(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        item: &ItemRef,
    ) -> Result<()> {
        if !self.agent_started(daemon, id).await? {
            return Ok(());
        }
        let subject = self.assigned_subject(item).await;
        let update = assignment_update(item, subject, uuid::Uuid::new_v4().to_string());
        let id = id.clone();
        let follow_ups = self
            .store
            .write(move |tx| queue_update(tx, &id, update))
            .await?;
        self.follow_up(daemon, follow_ups).await;
        Ok(())
    }

    async fn agent_started(&self, daemon: &dyn Daemon, id: &SpaceId) -> Result<bool> {
        let agents = daemon.agents().own_agents().await?;
        let launching = agent_queue::of_space(&self.store.state(), id)
            .iter()
            .any(|entry| matches!(entry.starts, Starts::Launch));
        Ok(needs_assignment(&agents, id, launching))
    }

    async fn assigned_subject(&self, item: &ItemRef) -> Result<Subject> {
        let kind = item.kind().item().context("a CI run cannot be assigned")?;
        let forge = self.forges.item_forge(item).await?;
        let account = self.forges.agent_account();
        let mut view = forge.view(&account, kind, item, true).await;
        forge
            .read_failed_logs(&account, std::slice::from_mut(&mut view))
            .await;
        Subject::item(&view)
    }
}

fn needs_assignment(agents: &OwnAgents, id: &SpaceId, launching: bool) -> bool {
    agents.runs(id) || (agents.has(id) && !launching)
}

fn assignment_update(item: &ItemRef, subject: Result<Subject>, delivery: String) -> Update {
    let (kind, message) = match subject {
        Ok(subject) => (UpdateKind::Assigned, subject.text),
        Err(error) => (
            UpdateKind::LookupFailed,
            format!(
                "Shoal assigned {item} but could not read it. Try `shoal view {item}`. {error:#}"
            ),
        ),
    };
    Update {
        url: item.to_string(),
        kind,
        message,
        delivery,
        check: None,
        workspace: None,
    }
}

#[cfg(test)]
mod tests;
