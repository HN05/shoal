//! The forge's side of the blocker sections: writing the sections of each
//! queued item, and reading which lines of the "Blocked by" sections Shoal
//! wrote someone deleted. Shoal writes as the agent account, as it adds
//! assignees, and reads as the user. Both hold the item's
//! `BlockerSections` claim, which a watch's poll reads as Shoal's own
//! change under way, and a write records its edit as Shoal's.
use std::collections::{BTreeMap, BTreeSet, HashMap};

use anyhow::{Context as _, Result};
use shoal_daemon_base::claims::{Claim, ClaimKind, Wanted};
use shoal_forge::items::action::ActionRequests;
use shoal_forge::items::item::ItemRequests;
use shoal_forge::updates::Edited;
use shoal_forge_types::items::{
    action::{Action, Edit},
    item::ItemState,
    link::ItemKind,
    reference::ItemRef,
};
use shoal_ids::space_ids::{SpaceId, SpaceNumber};
use shoal_protocol::progress::{Recording, SectionState};
use shoal_store::Write;

use super::{DeletedLines, Listed, Sections, deleted, queue, rewritten, sections, without_line};
use crate::Spaces;
use crate::daemon::Daemon;
use crate::follow_ups::FollowUps;
use crate::progress::dependencies::forge::IssueForge;
use crate::progress::issue_blockers::lines::{self, IssueLine};
use crate::progress::{dependencies::forge::worked_elsewhere, rows, stored, write};
use crate::time::UnixTime;

impl Spaces {
    /// The items whose sections wait to be written.
    pub fn queued_sections(&self) -> Vec<String> {
        queue::all(&self.store.state())
    }

    /// Write the sections of the queued item at the URL `item` as the
    /// blockers of every space list them, and record which lines it shows.
    /// One that fails stays queued.
    pub async fn write_item_sections(&self, daemon: &dyn Daemon, item: &str) -> Result<()> {
        let target: ItemRef = item.parse().context("read the item's URL")?;
        let identity = target.identity();
        // The body's claim keeps other rewrites of it off the read, the
        // sections' tells watches the change is Shoal's.
        let _body = self.claims.item_body(&identity).await?;
        let _claim = self.claim_sections([identity.clone()]).await?;
        let listing = self.start_sections(item).await?;
        let sections = sections(&identity, &listing.listed, &listing.lines, &listing.numbers);
        let shown = self.rewrite_body(daemon, &target, &sections).await?;
        self.finish_sections(daemon, item, listing.listed, shown)
            .await
    }

    /// Start the write of the queued item `item`, and read what its
    /// sections list.
    async fn start_sections(&self, item: &str) -> Result<Listing> {
        let item = item.to_owned();
        (self.store)
            .write(move |tx| {
                queue::start(tx, &item);
                Ok(Listing {
                    listed: rows::listed_blockers(&tx.state()),
                    lines: lines::all(&tx.state()),
                    numbers: rows::space_numbers(tx)?,
                })
            })
            .await
    }

    /// Give the body of `target` the sections `sections`, as the agent
    /// account, recording the edit as Shoal's. Returns the targets whose
    /// lines its "Blocked by" section shows.
    async fn rewrite_body(
        &self,
        daemon: &dyn Daemon,
        target: &ItemRef,
        sections: &Sections,
    ) -> Result<BTreeSet<String>> {
        let kind = (target.kind().item()).context("a CI run has no body")?;
        let number = target.number().get();
        let forge = self.forges.item_forge(target).await?;
        let account = self.forges.agent_account();
        let current = forge.read(&account, kind, number).await?;
        let rewritten = rewritten(&current.body, sections);
        if rewritten.body != current.body {
            let action = Action::edit(Edit {
                body: Some(rewritten.body),
                ..Edit::default()
            });
            let acted = forge.apply(&account, kind, number, &action).await?;
            (daemon.watches().record_shoal_edit(target, acted.edited)).await;
        }
        Ok(rewritten.shown)
    }

    /// Record which lines of the section of the queued item `item` now
    /// shows, of the blockers `listed`, and forget the item unless a change
    /// queued it again meanwhile.
    async fn finish_sections(
        &self,
        daemon: &dyn Daemon,
        item: &str,
        listed: Vec<Listed>,
        shown: BTreeSet<String>,
    ) -> Result<()> {
        let (item, now) = (item.to_owned(), UnixTime::now());
        let follow_ups = (self.store)
            .write(move |tx| {
                let identity = item.parse::<ItemRef>()?.identity();
                let follow_ups = mark_listed(tx, &identity, &listed, &shown, now)?;
                lines::mark_listed(tx, &identity, &shown);
                queue::written(tx, &item);
                Ok(follow_ups)
            })
            .await?;
        self.follow_up(daemon, follow_ups).await
    }

    /// Claim the body and the sections of `issue`, for an edit of its
    /// "Blocked by" section outside the writer, which the caller records
    /// before it drops them.
    pub(in crate::progress) async fn claim_section_edit(
        &self,
        issue: &ItemRef,
    ) -> Result<[Claim; 2]> {
        let identity = issue.identity();
        let body = self.claims.item_body(&identity).await?;
        let sections = self.claim_sections([identity]).await?;
        Ok([body, sections])
    }

    /// Take the lines that name `blocker` out of the "Blocked by" section
    /// of the issue of `target`, whoever wrote them, as the account that
    /// edits the issue, leaving the section's other lines. Returns the
    /// edit; none where the section has no such line.
    pub(in crate::progress) async fn remove_line(
        &self,
        target: &IssueForge,
        blocker: &ItemRef,
    ) -> Result<Option<Edited>> {
        let number = target.number.get();
        let forge = &target.forge;
        let current = forge.read(&target.account, ItemKind::Issue, number).await?;
        let Some(body) = without_line(&current.body, blocker.url()) else {
            return Ok(None);
        };
        let action = Action::edit(Edit {
            body: Some(body),
            ..Edit::default()
        });
        let acted = (forge.apply(&target.account, ItemKind::Issue, number, &action)).await?;
        Ok(Some(acted.edited))
    }

    /// Claim the sections of the items whose identities are `items`.
    async fn claim_sections(&self, items: impl IntoIterator<Item = String>) -> Result<Claim> {
        let wanted = Wanted::exclusive(ClaimKind::BlockerSections, items);
        self.claims.take(wanted).await
    }

    /// The lines of "Blocked by" sections that someone deleted, by their
    /// issue's identity and their blocker's target, among those of the
    /// blockers `listed` and the issues' own `lines` that the sections
    /// showed, reading each issue once, with the claim on those issues'
    /// sections, which the caller holds until it has cleared their
    /// blockers. An issue whose read fails
    /// counts as showing them all, and is logged. So does one a space of
    /// another machine of the hub works, whose section that machine
    /// writes with its own lines, and one the hub cannot tell of.
    pub(crate) async fn deleted_lines(
        &self,
        daemon: &dyn Daemon,
        listed: impl IntoIterator<Item = &Listed>,
        lines: &[IssueLine],
    ) -> Result<(DeletedLines, Option<Claim>)> {
        let by_issue = listed_by_issue(listed, lines);
        if by_issue.is_empty() {
            return Ok((BTreeSet::new(), None));
        }
        let claim = self.claim_sections(by_issue.keys().cloned()).await?;
        let mut lines = DeletedLines::new();
        for (identity, (issue, targets)) in by_issue {
            match worked_elsewhere(daemon, &issue).await {
                Ok(false) => {}
                Ok(true) => continue,
                // The other blockers clear on, with this issue's lines.
                Err(error) => {
                    crate::log!("spaces working {issue} elsewhere unread: {error:#}");
                    continue;
                }
            }
            let body = match self.issue_body(&issue).await {
                Ok(body) => body,
                Err(error) => {
                    crate::log!("blocker section of {issue} unread: {error:#}");
                    continue;
                }
            };
            let gone = deleted(&body, targets.iter().map(String::as_str));
            lines.extend(gone.into_iter().map(|target| (identity.clone(), target)));
        }
        Ok((lines, Some(claim)))
    }

    /// The open issues and PRs the "Blocked by" section of `issue` lists.
    /// An item that cannot be read, such as one deleted since, is left out
    /// and logged, and holds nothing.
    pub async fn section_blockers(&self, issue: &ItemRef) -> Result<Vec<ItemRef>> {
        let body = self.issue_body(issue).await?;
        let mut open = Vec::new();
        for item in super::listed_items(&body) {
            match self.item_state(&item).await {
                Ok(ItemState::Open) => open.push(item),
                Ok(_) => {}
                Err(error) => {
                    crate::log!(
                        "{item}, which {issue}'s Blocked by section lists, unread: {error:#}"
                    )
                }
            }
        }
        Ok(open)
    }

    async fn item_state(&self, item: &ItemRef) -> Result<ItemState> {
        let kind = (item.kind().item()).context("a CI run blocks no issue")?;
        let forge = self.forges.item_forge(item).await?;
        let account = self.forges.user_account();
        let read = forge.read(&account, kind, item.number().get()).await?;
        Ok(read.item.state)
    }

    async fn issue_body(&self, issue: &ItemRef) -> Result<String> {
        let forge = self.forges.item_forge(issue).await?;
        let account = self.forges.user_account();
        let number = issue.issue()?.get();
        Ok(forge.read(&account, ItemKind::Issue, number).await?.body)
    }
}

/// The targets of the blockers of `listed`, and of the issues' own
/// `lines`, whose lines a section showed, by their issue's identity, with
/// the issue.
fn listed_by_issue<'a>(
    listed: impl IntoIterator<Item = &'a Listed>,
    lines: &[IssueLine],
) -> BTreeMap<String, (ItemRef, BTreeSet<String>)> {
    let blockers = (listed.into_iter()).filter_map(|listed| {
        let stored = &listed.stored;
        match stored.section()? {
            (issue, SectionState::Listed) => Some((issue, stored.blocker.target.as_str())),
            (_, SectionState::Listing) => None,
        }
    });
    let own = (lines.iter())
        .filter(|line| line.listed)
        .map(|line| (&line.issue, line.target()));
    let mut by_issue: BTreeMap<String, (ItemRef, BTreeSet<String>)> = BTreeMap::new();
    for (issue, target) in blockers.chain(own) {
        let entry = by_issue
            .entry(issue.identity())
            .or_insert_with(|| (issue.clone(), BTreeSet::new()));
        entry.1.insert(target.to_owned());
    }
    by_issue
}

/// What the sections of an item list.
struct Listing {
    /// The blockers of every space a section lists.
    listed: Vec<Listed>,
    lines: Vec<IssueLine>,
    /// The number of each space a line may name.
    numbers: HashMap<SpaceId, SpaceNumber>,
}

/// Mark each blocker of `listed` whose line the section of the item whose
/// identity is `item` now shows, as `shown` names them, as listed.
/// Returns what follows the progress it changes.
fn mark_listed(
    tx: &Write<'_>,
    item: &str,
    listed: &[Listed],
    shown: &BTreeSet<String>,
    now: UnixTime,
) -> Result<FollowUps> {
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
    let mut follow_ups = FollowUps::default();
    for id in spaces {
        let Some((before, _)) = stored(&tx.state(), &id) else {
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
        let (_, written) = write(tx, &id, &before, after, &[], now)?;
        follow_ups = follow_ups.and(written);
    }
    Ok(follow_ups)
}
