use anyhow::Result;
use shoal_daemon_base::notifications::About;
use shoal_ids::{
    member_ids::MemberId,
    move_tickets::MoveTicket,
    space_ids::{SpaceId, SpaceNumber},
};
use shoal_protocol::alerts::AlertKind;
use shoal_protocol::hub::{
    Member,
    directory::{Conflict, Directory, KeptRemoved, RegisteredRepository, Report, SpaceOwner},
    numbering::{Numbering, Revision},
    worktrees::WorktreesReport,
};
use shoal_protocol::space_names::SpaceSelector;
use shoal_store::State;

use crate::follow_ups::FollowUps;
use crate::packages::handovers::claims;
use crate::{Hub, daemon::Daemon, time::UnixTime};

pub(crate) mod completion_owners;
pub(crate) mod numbers;
pub(crate) mod overlaps;
pub(crate) mod records;
#[cfg(any(test, feature = "test-support"))]
pub(crate) use records::seed_listed;
pub(crate) mod repositories;
mod restore_claims;
pub(crate) mod space_claims;
pub(crate) mod stored;
pub(crate) mod takeovers;
mod tickets;
pub(crate) mod worktrees;

pub(super) use records::{forget, listed_spaces, listed_under, owner};

pub(crate) fn claim_space(
    tx: &shoal_store::Write<'_>,
    member: &MemberId,
    id: &SpaceId,
) -> Result<()> {
    space_claims::claim(tx, member, id)
}

/// No later report of `member` releases the number once the claim is gone.
pub(crate) fn release_space_claim(
    tx: &shoal_store::Write<'_>,
    member: &MemberId,
    id: &SpaceId,
) -> Result<()> {
    space_claims::take_claim(tx, id, member)?;
    numbers::release(tx, member, id)
}

/// The claim its grant took counts from this revision, since `member` may have recorded the space
/// after it wrote a report the hub has yet to take.
pub(crate) fn keep_number_for_claim(
    tx: &shoal_store::Write<'_>,
    member: &MemberId,
    id: &SpaceId,
    number: SpaceNumber,
) -> Result<()> {
    space_claims::refresh(tx, member, id)?;
    numbers::keep_for_pooled_claim(tx, member, id, number)
}

/// The member the hub keeps `number` for outside its listing, such as one
/// of its spares.
pub(crate) fn number_holder(state: &State, number: SpaceNumber) -> Option<&MemberId> {
    numbers::holder(state, number)
}

pub(crate) fn recorded_elsewhere(state: &State, member: &MemberId, id: &SpaceId) -> bool {
    numbers::recorded_elsewhere(state, member, id)
}

/// Later than every revision taken before it committed, whatever the
/// clock does.
pub(crate) fn next_revision(tx: &shoal_store::Write<'_>) -> Result<Revision> {
    space_claims::next_revision(tx)
}

pub(crate) fn take_number_for_pool(
    tx: &shoal_store::Write<'_>,
    member: &MemberId,
    id: &SpaceId,
    number: SpaceNumber,
) -> Result<SpaceNumber> {
    numbers::take_for_pool(tx, member, id, number)
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Held {
    pub(crate) deferred: shoal_protocol::hub::notices::Deferred,
    pub(crate) reserved: Vec<SpaceNumber>,
    pub(crate) kept: KeptRemoved,
    pub(crate) present: Vec<SpaceId>,
}

/// What a machine registers and has besides its spaces; none for what is as it
/// last reported it.
#[derive(Debug, Clone, Default)]
pub(crate) struct Inventory {
    pub(crate) repositories: Option<Vec<RegisteredRepository>>,
    pub(crate) worktrees: Option<WorktreesReport>,
}

impl Hub {
    pub(super) async fn record_report(
        &self,
        daemon: &dyn Daemon,
        (member, report, notice_floor): (&MemberId, Report, u64),
        (mut held, inventory): (Held, Inventory),
        heard: Option<Revision>,
    ) -> Result<Numbering> {
        let member = member.clone();
        anyhow::ensure!(
            notice_floor <= i64::MAX as u64,
            "the report's notice sequence is out of range"
        );
        let reported = reported_spaces(&report);
        let (conflicts, overlaps, numbering, handovers, stale) = (self.store)
            .write(move |tx| {
                crate::notices::observe(tx, notice_floor);
                let refresh_completions = completion_owners::discard_stale(
                    &tx.state(),
                    &member,
                    heard,
                    &mut held.kept.completed,
                );
                numbers::reserve_held(tx, &member, &held.reserved)?;
                let (conflicts, returns) = records::apply(tx, &member, report)?;
                if let Some(heard) = heard {
                    release_abandoned_claims(tx, &member, &held, heard)?;
                }
                let handovers = claims::record_arrivals(tx, &member, &reported)?.and(returns);
                if let Some(repositories) = &inventory.repositories {
                    repositories::replace(tx, &member, repositories)?;
                }
                let stale = (inventory.worktrees.as_ref())
                    .map(|worktrees| worktrees::replace(tx, &member, worktrees))
                    .unwrap_or_default();
                numbers::replace_held(tx, &member)?;
                numbers::settle_reserved(tx, &member)?;
                let accepted_restores = records::keep(tx, &member, &held.kept);
                let (listed, _) = records::read(&tx.state());
                let overlaps = overlaps::due_overlaps(tx, &listed, &reported, UnixTime::now())?;
                let answered_in = space_claims::next_revision(tx)?;
                let reservations = crate::notices::reservations::for_report(
                    tx,
                    held.deferred,
                    &held.kept.restored,
                    &accepted_restores,
                )?;
                let numbering = Numbering {
                    reservations,
                    accepted_restores,
                    refresh_completions,
                    repositories: repositories::numbers_of(&tx.state(), &member),
                    worktrees: worktrees::numbering_of(&tx.state(), &member),
                    ..numbers::kept_for(tx, &member, answered_in)?
                };
                Ok((conflicts, overlaps, numbering, handovers, stale))
            })
            .await?;
        self.follow_up(handovers);
        self.ask_for_reports(stale).await?;
        self.delete_ended_packages().await;
        self.alert_conflicts(daemon, conflicts).await?;
        self.alert_overlaps(daemon, overlaps).await?;
        Ok(numbering)
    }

    async fn alert_conflicts(&self, daemon: &dyn Daemon, conflicts: Vec<Conflict>) -> Result<()> {
        if conflicts.is_empty() {
            return Ok(());
        }
        let machines = self.local_hub_overview(daemon).await?.members;
        for conflict in conflicts {
            let message = conflict_message(&conflict, &machines);
            self.notify(
                daemon,
                About::named(None),
                AlertKind::SpaceConflict,
                message.to_string(),
            )
            .await;
        }
        Ok(())
    }

    /// The write that records the claim reads whether its `ticket`'s move
    /// was settled and whether a `takeover`'s machine is connected again.
    pub(super) async fn record_space_claim(
        &self,
        member: &MemberId,
        id: &SpaceId,
        (ticket, takeover_through): (Option<&MoveTicket>, Option<u64>),
        last_issued_notice: u64,
    ) -> Result<(Option<SpaceNumber>, u64)> {
        let (member, id, ticket) = (member.clone(), id.clone(), ticket.cloned());
        let run = self.claims.run().as_str().to_owned();
        let own = self.own_member().await?;
        let (claimed, follow_ups) = self
            .store
            .write(move |tx| {
                if let Some(ticket) = &ticket {
                    tickets::record_claim(tx, &member, &id, ticket)?;
                }
                let follow_ups = match takeover_through {
                    Some(through) => {
                        let connected = claims::Connected {
                            run: &run,
                            own: &own,
                        };
                        claims::record_takeover(tx, &id, &member, connected, through)?
                    }
                    None => {
                        claims::ensure_not_handed_elsewhere(&tx.state(), &id, &member)?;
                        FollowUps::default()
                    }
                };
                crate::notices::ownership::returning(tx, &id, &member, last_issued_notice);
                space_claims::claim(tx, &member, &id)?;
                let number = numbers::keep_for_claim(tx, &member, &id)?;
                Ok(((number, crate::notices::floor(&tx.state())), follow_ups))
            })
            .await?;
        self.follow_up(follow_ups);
        Ok(claimed)
    }

    pub(super) async fn record_restore_claim(
        &self,
        member: &MemberId,
        id: &SpaceId,
    ) -> Result<(Option<SpaceNumber>, u64)> {
        let (member, id) = (member.clone(), id.clone());
        (self.store)
            .write(move |tx| {
                let number = restore_claims::claim(tx, &member, &id)?;
                Ok((number, crate::notices::floor(&tx.state())))
            })
            .await
    }

    pub(super) async fn record_settled_move(
        &self,
        id: &SpaceId,
        member: &MemberId,
        ticket: &MoveTicket,
    ) -> Result<bool> {
        let (id, member, ticket) = (id.clone(), member.clone(), ticket.clone());
        (self.store)
            .write(move |tx| tickets::settle(tx, &id, &member, &ticket))
            .await
    }

    pub(super) async fn local_directory(&self, daemon: &dyn Daemon) -> Result<Directory> {
        let machines = self.local_machines(daemon).await?;
        let own = self.own_member().await?;
        Ok(Directory {
            machines,
            ..directory_in(&self.store.state(), &own)
        })
    }

    pub(super) async fn local_repositories(&self, daemon: &dyn Daemon) -> Result<Directory> {
        let machines = self.local_machines(daemon).await?;
        let own = self.own_member().await?;
        let state = self.store.state();
        Ok(Directory {
            machines,
            repositories: repositories::read(&state),
            pooled: crate::pool::listed_pooled(&state, &own),
            ..Directory::default()
        })
    }

    async fn local_machines(&self, daemon: &dyn Daemon) -> Result<Vec<Member>> {
        Ok(self.local_hub_overview(daemon).await?.members)
    }

    pub(crate) async fn shown_space(&self, id: &SpaceId) -> SpaceSelector {
        shown(&self.store.state(), id)
    }

    pub(super) async fn local_space_owner(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        asker: &MemberId,
    ) -> Result<Option<SpaceOwner>> {
        let state = self.store.state();
        let Some((owner, moved_away)) = owner_as_seen(&state, id, asker)? else {
            return Ok(None);
        };
        let space = SpaceSelector::shown(id, numbers::of_space(&state, id));
        let machine = self.local_member(daemon, &owner).await?;
        Ok(machine.map(|machine| SpaceOwner {
            machine,
            space,
            moved_away,
        }))
    }

    pub(super) async fn local_listed_owner(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        asker: &MemberId,
    ) -> Result<Option<Member>> {
        match records::owner_seen_by(&self.store.state(), id, asker) {
            Some(owner) => self.local_member(daemon, &owner).await,
            None => Ok(None),
        }
    }

    pub(crate) async fn local_member(
        &self,
        daemon: &dyn Daemon,
        id: &MemberId,
    ) -> Result<Option<Member>> {
        let members = self.local_hub_overview(daemon).await?.members;
        Ok(members.into_iter().find(|member| member.id == *id))
    }
}

fn owner_as_seen(
    state: &State,
    id: &SpaceId,
    asker: &MemberId,
) -> Result<Option<(MemberId, bool)>> {
    if let Some(to) = claims::handed_elsewhere(state, id, asker)? {
        return Ok(Some((to, false)));
    }
    let owner = records::owner_seen_by(state, id, asker);
    Ok(owner.map(|owner| (owner, records::listed_moved_away(state, id))))
}

/// Each space it lists on a machine, in the pool or claimed comes from the
/// one snapshot, so a space that moves from one to another shows in one of
/// them.
pub(crate) fn directory_in(state: &State, own: &MemberId) -> Directory {
    let (spaces, conflicts) = records::read(state);
    Directory {
        spaces,
        conflicts,
        kept: records::kept(state),
        pooled: crate::pool::listed_pooled(state, own),
        claimed: space_claims::unlisted(state),
        ..Directory::default()
    }
}

pub(crate) fn shown(state: &State, id: &SpaceId) -> SpaceSelector {
    SpaceSelector::shown(id, numbers::of_listed(state, id))
}

fn release_abandoned_claims(
    tx: &shoal_store::Write<'_>,
    member: &MemberId,
    held: &Held,
    heard: Revision,
) -> Result<()> {
    let present = (held.present.iter()).chain(&held.kept.records);
    let present = present.cloned().collect();
    let granted = crate::pool::granted_spaces(&tx.state(), member);
    let kept = space_claims::Kept {
        heard,
        present: &present,
        granted: &granted,
    };
    space_claims::release_abandoned(tx, member, &kept)
}

fn reported_spaces(report: &Report) -> std::collections::HashSet<SpaceId> {
    let spaces = match report {
        Report::Whole(spaces) => spaces,
        Report::Changes { changed, .. } => changed,
    };
    spaces.iter().map(|space| space.id.clone()).collect()
}

/// Only the space's ID selects it on the machine of the copy.
fn conflict_message(conflict: &Conflict, machines: &[Member]) -> String {
    let name = |id: &MemberId| {
        (machines.iter().find(|machine| &machine.id == id))
            .map_or_else(|| id.to_string(), |machine| machine.name.clone())
    };
    let (space, copy, owner) = (&conflict.space, name(&conflict.copy), name(&conflict.owner));
    format!(
        "Machine {copy} has space {} ({space}), which runs on {owner} as well; the hub lists and routes to {owner}'s only. On {copy}, remove its copy with shoal rm {space}, or keep it as a new space with shoal start --copy {space} first",
        conflict.name,
    )
}
