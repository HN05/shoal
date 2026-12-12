//! The hub's directory of every joined machine's spaces.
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
};
use shoal_protocol::space_names::SpaceSelector;
use shoal_store::State;

use crate::follow_ups::FollowUps;
use crate::packages::handovers::claims;
use crate::{Hub, daemon::Daemon, time::UnixTime};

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

pub(super) use records::{forget, listed_spaces, listed_under, owner};

/// Record that `member` claims the space `id`, as for a pooled start
/// granted to it.
pub(crate) fn claim_space(
    tx: &shoal_store::Write<'_>,
    member: &MemberId,
    id: &SpaceId,
) -> Result<()> {
    space_claims::claim(tx, member, id)
}

/// Drop `member`'s claim of the space `id`, which it will not record, with
/// the number the hub kept for it there, which no later report of `member`
/// releases once the claim is gone.
pub(crate) fn release_space_claim(
    tx: &shoal_store::Write<'_>,
    member: &MemberId,
    id: &SpaceId,
) -> Result<()> {
    space_claims::take_claim(tx, id, member)?;
    numbers::release(tx, member, id)
}

/// Keep `number` for the pooled space `id`, which `member` claimed and
/// recorded, until `member` lists the space. The claim its grant took
/// counts from this revision, since `member` may have recorded the space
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

/// Whether a machine other than `member` records the space `id`: the
/// directory lists it there, or the hub keeps its number for that machine.
pub(crate) fn recorded_elsewhere(state: &State, member: &MemberId, id: &SpaceId) -> bool {
    numbers::recorded_elsewhere(state, member, id)
}

/// The hub's next revision, later than every one taken before it
/// committed, whatever its clock does.
pub(crate) fn next_revision(tx: &shoal_store::Write<'_>) -> Result<Revision> {
    space_claims::next_revision(tx)
}

/// The number the pooled space `id` keeps, which `member` sends to the
/// pool numbered `number`.
pub(crate) fn take_number_for_pool(
    tx: &shoal_store::Write<'_>,
    member: &MemberId,
    id: &SpaceId,
    number: SpaceNumber,
) -> Result<SpaceNumber> {
    numbers::take_for_pool(tx, member, id, number)
}

/// What a machine holds of the spaces it has not, which it reports with
/// its spaces: the numbers no other space may take, as for a removed
/// space's issue proposals, and the removed spaces whose records or files
/// it keeps.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Held {
    pub(crate) reserved: Vec<SpaceNumber>,
    pub(crate) kept: KeptRemoved,
    /// The spaces it had as it read `kept`, in the same read.
    pub(crate) present: Vec<SpaceId>,
}

impl Hub {
    /// Record the machine `member`'s `report` of its spaces, what it `held`
    /// without them, and its `repositories`, none when they did not change.
    /// Releases what the hub keeps for the spaces it claimed and no longer
    /// has, as of the answer it `heard` before it wrote the report. Alerts
    /// the user to each reported space ID another machine owns, tells the
    /// spaces that came to work an issue a space of another machine works,
    /// ends the import of each space a hand-over had it claim, and deletes
    /// the packages of the spaces that ended there. Returns the numbers the
    /// hub keeps for the machine.
    pub(super) async fn record_report(
        &self,
        daemon: &dyn Daemon,
        (member, report): (&MemberId, Report),
        (held, repositories): (Held, Option<Vec<RegisteredRepository>>),
        heard: Option<Revision>,
    ) -> Result<Numbering> {
        let member = member.clone();
        let reported = reported_spaces(&report);
        let (conflicts, overlaps, numbering, arrivals) = (self.store)
            .write(move |tx| {
                numbers::reserve_held(tx, &member, &held.reserved)?;
                let conflicts = records::apply(tx, &member, report)?;
                if let Some(heard) = heard {
                    release_abandoned_claims(tx, &member, &held, heard)?;
                }
                let arrivals = claims::record_arrivals(tx, &member, &reported)?;
                if let Some(repositories) = &repositories {
                    repositories::replace(tx, &member, repositories)?;
                }
                numbers::replace_held(tx, &member)?;
                numbers::settle_reserved(tx, &member)?;
                records::keep(tx, &member, &held.kept)?;
                let (listed, _) = records::read(&tx.state());
                let overlaps = overlaps::due_overlaps(tx, &listed, &reported, UnixTime::now())?;
                let answered_in = space_claims::next_revision(tx)?;
                let numbering = Numbering {
                    repositories: repositories::numbers_of(&tx.state(), &member),
                    ..numbers::kept_for(tx, &member, answered_in)?
                };
                Ok((conflicts, overlaps, numbering, arrivals))
            })
            .await?;
        self.follow_up(arrivals);
        // A space that ended, or whose ID another machine took over, takes
        // its package with it.
        self.delete_ended_packages().await;
        self.alert_conflicts(daemon, conflicts).await?;
        self.alert_overlaps(daemon, overlaps).await?;
        Ok(numbering)
    }

    /// Alert the user to each of `conflicts`, which a report raised.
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

    /// Record that the machine `member` claims the space `id`, which it imports
    /// as another machine moves it there. Returns the number the space keeps,
    /// if the directory lists it. The claim is refused for the `ticket` of a
    /// move its source settled, and for a `takeover` once the space's machine
    /// is connected again, as the write that records it reads.
    pub(super) async fn record_space_claim(
        &self,
        member: &MemberId,
        id: &SpaceId,
        (ticket, takeover): (Option<&MoveTicket>, bool),
    ) -> Result<Option<SpaceNumber>> {
        let (member, id, ticket) = (member.clone(), id.clone(), ticket.cloned());
        let run = self.claims.run().as_str().to_owned();
        let own = self.own_member().await?;
        let (claimed, follow_ups) = self
            .store
            .write(move |tx| {
                if let Some(ticket) = &ticket {
                    tickets::record_claim(tx, &member, &id, ticket)?;
                }
                let follow_ups = match takeover {
                    true => {
                        let connected = claims::Connected {
                            run: &run,
                            own: &own,
                        };
                        claims::record_takeover(tx, &id, &member, connected)?
                    }
                    false => {
                        claims::ensure_not_handed_elsewhere(&tx.state(), &id, &member)?;
                        FollowUps::default()
                    }
                };
                space_claims::claim(tx, &member, &id)?;
                Ok((numbers::keep_for_claim(tx, &member, &id)?, follow_ups))
            })
            .await?;
        self.follow_up(follow_ups);
        Ok(claimed)
    }

    /// Record that the machine `member` claims the space `id`, whose removal
    /// record it restores while the directory lists the space on a machine
    /// that reported it moved away. Returns the number the space keeps.
    /// Refused while another machine runs the space or claims it.
    pub(super) async fn record_restore_claim(
        &self,
        member: &MemberId,
        id: &SpaceId,
    ) -> Result<Option<SpaceNumber>> {
        let (member, id) = (member.clone(), id.clone());
        (self.store)
            .write(move |tx| restore_claims::claim(tx, &member, &id))
            .await
    }

    /// Settle the move `ticket` of the space `id` to the machine `member`:
    /// whether that machine claimed it; when not, its later claims with the
    /// ticket are refused.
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

    /// The directory this daemon keeps as the hub: its machines, with
    /// whether each is connected and when it was last seen, their spaces,
    /// and the removed ones whose records or files they keep, without the
    /// repositories
    /// [`Self::local_repositories`] lists.
    pub(super) async fn local_directory(&self, daemon: &dyn Daemon) -> Result<Directory> {
        let machines = self.local_machines(daemon).await?;
        let state = self.store.state();
        let ((spaces, conflicts), kept) = (records::read(&state), records::kept(&state));
        Ok(Directory {
            machines,
            spaces,
            conflicts,
            kept,
            pooled: self.listed_pooled().await?,
            claimed: space_claims::unlisted(&state),
            ..Directory::default()
        })
    }

    /// The directory this daemon keeps as the hub without the machines'
    /// spaces: its machines, the repositories each registers and the starts
    /// that wait in its pool.
    pub(super) async fn local_repositories(&self, daemon: &dyn Daemon) -> Result<Directory> {
        let machines = self.local_machines(daemon).await?;
        let repositories = repositories::read(&self.store.state());
        Ok(Directory {
            machines,
            repositories,
            pooled: self.listed_pooled().await?,
            ..Directory::default()
        })
    }

    /// The machines this daemon's directory lists as the hub, with whether
    /// each is connected and when it was last seen.
    async fn local_machines(&self, daemon: &dyn Daemon) -> Result<Vec<Member>> {
        Ok(self.local_hub_overview(daemon).await?.members)
    }

    /// What a message selects the space `id` by: the number the directory
    /// lists it with, else its ID, which a directory it cannot read leaves
    /// it.
    pub(crate) async fn shown_space(&self, id: &SpaceId) -> SpaceSelector {
        shown(&self.store.state(), id)
    }

    /// The machine that owns the space `id` in this hub's directory, as
    /// `asker` sees it, as [`owner_as_seen`] says.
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

    /// The machine the directory lists the space `id` under, as `asker`
    /// sees it: none while `asker` claims it.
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

    /// The machine `id` of this hub's directory, if it lists one.
    async fn local_member(&self, daemon: &dyn Daemon, id: &MemberId) -> Result<Option<Member>> {
        let members = self.local_hub_overview(daemon).await?.members;
        Ok(members.into_iter().find(|member| member.id == *id))
    }
}

/// The machine that owns the space `id` as `asker` sees it, with whether
/// it last reported the space moved away: the machine other than `asker`
/// the hub hands the space over to, whatever the directory lists; else the
/// machine the directory lists it under, none while `asker` claims it,
/// which it opens as another machine moves it there.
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

/// What a message selects the space `id` by: the number the directory
/// lists it with, else its ID.
pub(crate) fn shown(state: &State, id: &SpaceId) -> SpaceSelector {
    SpaceSelector::shown(id, numbers::of_listed(state, id))
}

/// Release the claims of `member`, whose report this transaction applied,
/// that it no longer needs, as of the answer it `heard` before it wrote the
/// report, with the spaces it `held` or kept the removal records of.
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

/// The spaces `report` reports.
fn reported_spaces(report: &Report) -> std::collections::HashSet<SpaceId> {
    let spaces = match report {
        Report::Whole(spaces) => spaces,
        Report::Changes { changed, .. } => changed,
    };
    spaces.iter().map(|space| space.id.clone()).collect()
}

/// The alert that `conflict` raised, naming the command that resolves it on
/// the machine of the copy, which only the ID selects there.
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
