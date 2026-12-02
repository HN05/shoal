//! The forge's side of the blocker sections: writing the sections of each
//! queued item. Shoal writes as the agent account, as it adds assignees.
//! Each write holds the item's `BlockerSections` claim, which a watch's
//! poll reads as Shoal's own change under way, and records its edit as
//! Shoal's.
use std::collections::BTreeSet;

use anyhow::{Context as _, Result};
use shoal_daemon_base::claims::{Claim, ClaimKind, Wanted};
use shoal_forge::items::action::ActionRequests;
use shoal_forge::items::item::ItemRequests;
use shoal_forge_types::items::{
    action::{Action, Edit},
    reference::ItemRef,
};
use shoal_protocol::progress::{Recording, SectionState};
use shoal_store::Write;

use super::{Listed, queue, rewritten, sections};
use crate::Spaces;
use crate::daemon::Daemon;
use crate::progress::{rows, stored, write};
use crate::time::UnixTime;

impl Spaces {
    /// The items whose sections wait to be written.
    pub async fn queued_sections(&self) -> Result<Vec<String>> {
        self.store.read(queue::all).await
    }

    /// Write the sections of the queued item at the URL `item` as the
    /// blockers of every space list them, and record which lines it shows.
    /// One that fails stays queued.
    pub async fn write_item_sections(&self, daemon: &dyn Daemon, item: &str) -> Result<()> {
        let target: ItemRef = item.parse().context("read the item's URL")?;
        let identity = target.identity();
        let _claim = self.claim_sections([identity.clone()]).await?;
        let starting = item.to_owned();
        let (listed, numbers) = (self.store)
            .write(move |tx| {
                queue::start(tx, &starting)?;
                Ok((rows::listed_blockers(tx)?, rows::space_numbers(tx)?))
            })
            .await?;
        let sections = sections(&identity, &listed, &numbers);
        let kind = (target.kind().item()).context("a CI run has no body")?;
        let number = target.number().get();
        let forge = self.forges.item_forge(&target).await?;
        let account = self.forges.agent_account();
        let current = forge.read(&account, kind, number).await?;
        let rewritten = rewritten(&current.body, &sections);
        if rewritten.body != current.body {
            let action = Action::edit(Edit {
                body: Some(rewritten.body),
                ..Edit::default()
            });
            let acted = forge.apply(&account, kind, number, &action).await?;
            (daemon.watches().record_shoal_edit(&target, acted.edited)).await;
        }
        let (item, now) = (item.to_owned(), UnixTime::now());
        let shown = rewritten.shown;
        (self.store)
            .write(move |tx| {
                mark_listed(tx, &identity, &listed, &shown, now)?;
                queue::written(tx, &item)
            })
            .await
    }

    /// Claim the sections of the items whose identities are `items`.
    async fn claim_sections(&self, items: impl IntoIterator<Item = String>) -> Result<Claim> {
        let wanted = Wanted::exclusive(ClaimKind::BlockerSections, items);
        self.claims.take(wanted).await
    }
}

/// Mark each blocker of `listed` whose line the section of the item whose
/// identity is `item` now shows, as `shown` names them, as listed.
fn mark_listed(
    tx: &Write<'_>,
    item: &str,
    listed: &[Listed],
    shown: &BTreeSet<String>,
    now: UnixTime,
) -> Result<()> {
    let spaces: BTreeSet<_> = (listed.iter())
        .filter(|listed| {
            let section = listed.stored.section();
            section.is_some_and(|(issue, state)| {
                state == SectionState::Listing
                    && issue.identity() == item
                    && shown.contains(&listed.stored.blocker.target)
            })
        })
        .map(|listed| listed.space.clone())
        .collect();
    for id in spaces {
        let Some((before, _)) = stored(tx, &id)? else {
            continue;
        };
        let mut after = before.clone();
        for stored in &mut after.blockers {
            let target = stored.blocker.target.clone();
            if let Some(Recording::Section { issue, state }) = &mut stored.blocker.recorded
                && issue.identity() == item
                && shown.contains(&target)
            {
                *state = SectionState::Listed;
            }
        }
        write(tx, &id, &before, after, &[], now)?;
    }
    Ok(())
}
