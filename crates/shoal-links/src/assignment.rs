pub(crate) mod pending;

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
    Write,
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
    pub(crate) fn record(
        self,
        tx: &Write<'_>,
        id: &SpaceId,
        items: Vec<ItemRef>,
        new: bool,
        agents: &OwnAgents,
    ) -> FollowUps {
        let launching = agent_queue::of_space(&tx.state(), id)
            .iter()
            .any(|entry| matches!(entry.starts, Starts::Launch));
        let deliver = self.delivers(new, needs_assignment(agents, id, launching));
        if deliver {
            for item in &items {
                pending::record(tx, id, item);
            }
        }
        watch_and_deliver(id, items, deliver)
    }

    fn delivers(self, new: bool, started: bool) -> bool {
        new && started && self == Self::Existing
    }
}

fn watch_and_deliver(id: &SpaceId, items: Vec<ItemRef>, deliver: bool) -> FollowUps {
    if items.is_empty() {
        return FollowUps::default();
    }
    let start = FollowUp::StartWatches(id.clone(), items.clone());
    let mut calls = FollowUps::call(start);
    if deliver {
        for item in items {
            calls = calls.then(FollowUp::DeliverAssignment(id.clone(), item));
        }
    }
    calls
}

impl Links {
    pub(crate) async fn recover_assignments(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
    ) -> Result<()> {
        if pending::items(&self.store.state(), id).is_empty() {
            return Ok(());
        }
        let _claim = self.claims.space_items([id]).await?;
        let items = pending::items(&self.store.state(), id);
        self.follow_up(daemon, watch_and_deliver(id, items, true))
            .await;
        Ok(())
    }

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
        let subject = self.assigned_subject(item).await;
        let update = assignment_update(item, subject, uuid::Uuid::new_v4().to_string());
        let id = id.clone();
        let follow_ups = self
            .store
            .write(move |tx| {
                if pending::forget(tx, &id, &update.url) {
                    queue_update(tx, &id, update)
                } else {
                    Ok(FollowUps::default())
                }
            })
            .await?;
        self.follow_up(daemon, follow_ups).await;
        Ok(())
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
