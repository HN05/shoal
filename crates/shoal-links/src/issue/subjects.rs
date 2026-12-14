use std::sync::Arc;

use anyhow::Result;
use shoal_core::config::modes::ModeName;
use shoal_forge_types::items::reference::ItemRef;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{links::issue::Claim, model::Relation};
use shoal_store::{Read, State, spaces};

use super::workers::{self, Claimant};
use crate::{
    Links,
    daemon::Daemon,
    follow_ups::{FollowUp, FollowUps},
    records::items,
};

fn planning(state: &State, id: &SpaceId) -> bool {
    spaces::space(state, id).is_some_and(|space| space.record.mode == Some(ModeName::PLAN))
}

pub(crate) fn plans(state: &State) -> impl Iterator<Item = (&SpaceId, &str)> {
    items::subjects(state).filter(|(id, _)| planning(state, id))
}

impl Links {
    pub async fn relate_subject(
        self: &Arc<Self>,
        daemon: &dyn Daemon,
        id: &SpaceId,
        url: ItemRef,
        title: Option<String>,
        claim: Claim,
    ) -> Result<()> {
        let _claim = self.claims.space_items([id]).await?;
        let (links, id) = (self.clone(), id.clone());
        let follow = self
            .store
            .write(move |tx| {
                links.check_plan(&tx.read(), &id, &url, claim)?;
                links.record(
                    tx,
                    &id,
                    Relation::Related,
                    url.kind(),
                    url.url(),
                    title.as_deref(),
                )?;
                items::mark_subject(tx, &id, url.url());
                Ok(FollowUps::call(FollowUp::StartWatches(id, vec![url])))
            })
            .await?;
        self.follow_up(daemon, follow).await;
        Ok(())
    }

    pub(crate) async fn restore_subject(
        self: &Arc<Self>,
        daemon: &dyn Daemon,
        id: &SpaceId,
        issue: &ItemRef,
    ) -> Result<()> {
        let _claim = self.claims.space_items([id]).await?;
        let (id, issue) = (id.clone(), issue.clone());
        let follow = self
            .store
            .write(move |tx| {
                let related = crate::linked::recorded_items(&tx.state(), &id, Relation::Related)?;
                if !related.iter().any(|item| {
                    item.url == issue
                        && item.kind() == shoal_forge_types::items::link::LinkKind::Issue
                }) {
                    return Ok(FollowUps::default());
                }
                items::mark_subject(tx, &id, issue.url());
                Ok(FollowUps::call(FollowUp::StartWatches(id, vec![issue])))
            })
            .await?;
        self.follow_up(daemon, follow).await;
        Ok(())
    }

    fn check_plan(&self, read: &Read, id: &SpaceId, url: &ItemRef, claim: Claim) -> Result<()> {
        if !claim.is_sole() || !planning(read.state(), id) {
            return Ok(());
        }
        let line = workers::ancestor_line(read, Claimant::Space(id));
        let others = plans(read.state())
            .filter(|(space, issue)| {
                *issue == url.url()
                    && !line.contains(*space)
                    && !self.records.spaces().space_done(read.state(), space)
            })
            .map(|(space, _)| workers::space_worker(read, space))
            .collect::<Result<Vec<_>>>()?;
        if !others.is_empty() {
            return Err(workers::refusal(url, &others).into());
        }
        Ok(())
    }
}
