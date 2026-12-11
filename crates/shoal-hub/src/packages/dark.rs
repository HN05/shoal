//! The hub's record of the machines that went dark, as by an announced
//! sleep or shutdown, a link that dropped while at risk, or a planned
//! restart or proven refusals that did not end in time, kept in its store so a restart of the
//! hub's daemon changes nothing.
use std::collections::HashSet;

use anyhow::Result;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_protocol::hub::{availability::Availability, dark::Lagging, directory::Directory};
use shoal_store::kinds::{Index, OnRemove, Reference};
use shoal_store::{Key, State, Write};
use tokio::sync::Notify;

use crate::members::record::HubMemberKind;
use crate::{Hub, daemon::Daemon, log, members::record, multiplex::End, time::UnixTime};
pub(crate) use refusals::ProvenRefusals;
pub(crate) use restarts::PlannedRestart;

shoal_store::stored_record! {
    /// A space of a dark machine whose package lacked changes as it went
    /// dark, with since when, none when that is unknown.
    pub(crate) LagKind(StoredLag) kind hub_dark_lags {
        const REFERENCES: &'static [Reference<StoredLag>] = &[Reference::kind::<HubMemberKind>(
            "member",
            |lag| Some(Key::new(lag.member_id.as_str())),
            OnRemove::Refuse,
        )];
        const INDEXES: &'static [Index<StoredLag>] = &[LAGS_BY_MEMBER];

        fn key(lag: &StoredLag) -> Key {
            Key::new(lag.space_id.as_str())
        }
    }
    schema = crate::SCHEMA;
    writer = LagWriter;
    samples = tests::lags();
}

shoal_store::stored_record! {
    /// A space of a dark machine that had something to do before its
    /// shutdown's stop, as its notice named it.
    pub(crate) BusyKind(DarkSpace) kind hub_dark_busy {
        const REFERENCES: &'static [Reference<DarkSpace>] = &[Reference::kind::<HubMemberKind>(
            "member",
            |busy| Some(Key::new(busy.member_id.as_str())),
            OnRemove::Refuse,
        )];
        const INDEXES: &'static [Index<DarkSpace>] = &[BUSY_BY_MEMBER];

        fn key(busy: &DarkSpace) -> Key {
            Key::new(busy.space_id.as_str())
        }
    }
    schema = crate::SCHEMA;
    writer = BusyWriter;
    samples = tests::dark_spaces();
}

shoal_store::stored_record! {
    /// A space of a dark machine the hub tried to take over, which it does
    /// not try again while the machine stays dark.
    pub(crate) TriedKind(DarkSpace) kind hub_dark_tried {
        const REFERENCES: &'static [Reference<DarkSpace>] = &[Reference::kind::<HubMemberKind>(
            "member",
            |tried| Some(Key::new(tried.member_id.as_str())),
            OnRemove::Refuse,
        )];
        const INDEXES: &'static [Index<DarkSpace>] = &[TRIED_BY_MEMBER];

        fn key(tried: &DarkSpace) -> Key {
            Key::of(&[tried.member_id.as_str(), tried.space_id.as_str()])
        }
    }
    schema = crate::SCHEMA;
    writer = TriedWriter;
    samples = tests::dark_spaces();
}

/// The lags of each dark machine.
const LAGS_BY_MEMBER: Index<StoredLag> = Index {
    name: "by_member",
    key: |lag| Some(Key::new(lag.member_id.as_str())),
};

const BUSY_BY_MEMBER: Index<DarkSpace> = Index {
    name: "by_member",
    key: |busy| Some(Key::new(busy.member_id.as_str())),
};

const TRIED_BY_MEMBER: Index<DarkSpace> = Index {
    name: "by_member",
    key: |tried| Some(Key::new(tried.member_id.as_str())),
};

#[derive(Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredLag {
    space_id: SpaceId,
    member_id: MemberId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since: Option<UnixTime>,
}

/// A space of a dark machine.
#[derive(Serialize, Deserialize, JsonSchema)]
pub(crate) struct DarkSpace {
    space_id: SpaceId,
    member_id: MemberId,
}

/// What the hub keeps in memory of the machines that went dark.
#[derive(Default)]
pub(crate) struct DarkMachines {
    /// Wakes the look for spaces to take over, as once the hub holds an
    /// update for a machine that went dark.
    look: Notify,
}

impl DarkMachines {
    /// Look for spaces to take over now.
    pub(crate) fn look(&self) {
        self.look.notify_one();
    }
}

impl Hub {
    /// As the hub: take `member`'s notice that it goes dark now, with the
    /// spaces whose packages lack changes and those `busy` before a
    /// shutdown's stop, in place of any record of it going dark before.
    pub(crate) async fn hear_going_dark(
        &self,
        member: &MemberId,
        (lagging, busy): (Vec<Lagging>, Vec<SpaceId>),
    ) -> Result<()> {
        let member = member.clone();
        let now = UnixTime::now();
        (self.store)
            .write(move |tx| record(tx, &member, now, (&lagging, &busy)))
            .await?;
        self.dark.look();
        Ok(())
    }

    /// As the hub: forget that `member` went dark or restarts, once its
    /// link opened or it said it stays.
    pub(crate) async fn hear_back(&self, member: &MemberId) {
        let id = member.clone();
        if let Err(error) = self.store.write(move |tx| forget(tx, &id)).await {
            log!("hub: could not forget that machine {member} went dark: {error:#}");
        }
    }

    /// As the hub: hear the `end` of `member`'s link, as [`link_end`]
    /// decides, unless it went dark already. A machine that went dark may be
    /// due for its takeover once its link is down.
    pub(crate) async fn hear_link_end(&self, daemon: &dyn Daemon, member: &MemberId, end: &End) {
        let ended = Ended {
            at: UnixTime::now(),
            by_hub: matches!(end, End::Stopped),
            at_risk: self.capacities.at_risk(member),
        };
        let recorded = async {
            // Read only where the end may count as going dark.
            let lagging = match ended.at_risk && !ended.by_hub {
                true => reported_lags(&self.local_directory(daemon).await?, member),
                false => Vec::new(),
            };
            let member = member.clone();
            (self.store)
                .write(move |tx| record_link_end(tx, &member, ended, &lagging))
                .await
        };
        if let Err(error) = recorded.await {
            log!("hub: could not record the end of machine {member}'s link: {error:#}");
        }
        self.dark.look();
    }
}

/// How a member's link ended: when, whether the hub stopped it itself, as
/// once its role ends or it revokes the member, and whether the member's
/// last report said it was at risk.
#[derive(Debug, Clone, Copy)]
struct Ended {
    at: UnixTime,
    by_hub: bool,
    at_risk: bool,
}

/// What the end of a member's link means for it.
#[derive(Debug, PartialEq, Eq)]
enum LinkEnd {
    /// Nothing: it stays as it was.
    Silence,
    /// It goes dark now.
    GoesDark,
    /// It is away for the planned restart it announced.
    Restarting(PlannedRestart),
}

/// What a link that `ended` means for a member that announced `restart`, if
/// any. A link the hub stopped itself says nothing of the member. Another
/// one drops: after a notice of a planned restart it starts the restart's
/// window, and otherwise it counts as going dark when the member was at
/// risk.
fn link_end(ended: Ended, restart: Option<PlannedRestart>) -> LinkEnd {
    match restart {
        _ if ended.by_hub => LinkEnd::Silence,
        Some(restart) => LinkEnd::Restarting(restart.dropped(ended.at, ended.at_risk)),
        None if ended.at_risk => LinkEnd::GoesDark,
        None => LinkEnd::Silence,
    }
}

/// Record what the end of `member`'s link means, as [`link_end`] decides,
/// its packages lacking what `lagging` says should it go dark, unless it
/// went dark already.
fn record_link_end(
    tx: &Write<'_>,
    member: &MemberId,
    ended: Ended,
    lagging: &[Lagging],
) -> Result<()> {
    let state = tx.state();
    if dark_at(&state, member).is_some() {
        return Ok(());
    }
    match link_end(ended, restarts::of(&state, member)) {
        LinkEnd::Silence => Ok(()),
        LinkEnd::GoesDark => record(tx, member, ended.at, (lagging, &[])),
        LinkEnd::Restarting(restart) => {
            record::update(tx, member, |stored| stored.restart = Some(restart)).map(drop)
        }
    }
}

/// What the packages of `member`'s spaces lacked as `directory` lists
/// them: since when each space of an intermittent machine had changes its
/// package lacks, and for any other machine, which keeps no packages
/// current, an unknown lag for every space.
fn reported_lags(directory: &Directory, member: &MemberId) -> Vec<Lagging> {
    let intermittent = (directory.machines.iter())
        .find(|machine| &machine.id == member)
        .and_then(|machine| machine.availability)
        .is_some_and(|told| told.availability == Availability::Intermittent);
    (directory.spaces.iter())
        .filter(|listed| &listed.machine == member)
        .filter_map(|listed| {
            let since = listed.space.unsent_since;
            (!intermittent || since.is_some()).then(|| Lagging {
                space: listed.space.id.clone(),
                since: since.filter(|_| intermittent),
            })
        })
        .collect()
}

/// Record that `member` went dark at `at`, its packages lacking what
/// `lagging` says and the `busy` spaces having had something to do, in
/// place of any record of it going dark before.
fn record(
    tx: &Write<'_>,
    member: &MemberId,
    at: UnixTime,
    (lagging, busy): (&[Lagging], &[SpaceId]),
) -> Result<()> {
    record::update(tx, member, |stored| stored.dark_at = Some(at))?;
    write_lags(tx, member, (lagging, busy))
}

/// Keep `lagging` and `busy` as what `member` reported going dark, in
/// place of what it reported before.
fn write_lags(
    tx: &Write<'_>,
    member: &MemberId,
    (lagging, busy): (&[Lagging], &[SpaceId]),
) -> Result<()> {
    forget_lags_and_busy(tx, member);
    for lag in lagging {
        let stored = StoredLag {
            space_id: lag.space.clone(),
            member_id: member.clone(),
            since: lag.since,
        };
        tx.put(&LagWriter::new(), stored);
    }
    for id in busy {
        let busy = DarkSpace {
            space_id: id.clone(),
            member_id: member.clone(),
        };
        tx.put(&BusyWriter::new(), busy);
    }
    Ok(())
}

/// Forget what `member` reported lagging and busy as it went dark.
fn forget_lags_and_busy(tx: &Write<'_>, member: &MemberId) {
    let state = tx.state();
    let key = Key::new(member.as_str());
    for lag in state.find::<LagKind>(&LAGS_BY_MEMBER, &key) {
        tx.remove(&LagWriter::new(), &Key::new(lag.space_id.as_str()));
    }
    for busy in state.find::<BusyKind>(&BUSY_BY_MEMBER, &key) {
        tx.remove(&BusyWriter::new(), &Key::new(busy.space_id.as_str()));
    }
}

/// The spaces of `member` that its shutdown's notice named as having had
/// something to do before the stop, while it is dark.
pub(super) fn busy_of(state: &State, member: &MemberId) -> HashSet<SpaceId> {
    (state.find::<BusyKind>(&BUSY_BY_MEMBER, &Key::new(member.as_str())))
        .map(|busy| busy.space_id.clone())
        .collect()
}

/// The spaces of `member` the hub tried to take over while it is dark.
pub(super) fn tried_of(state: &State, member: &MemberId) -> HashSet<SpaceId> {
    (state.find::<TriedKind>(&TRIED_BY_MEMBER, &Key::new(member.as_str())))
        .map(|tried| tried.space_id.clone())
        .collect()
}

/// Since when each space `member` reported lagging as it went dark lags.
pub(super) fn lags_of(
    state: &State,
    member: &MemberId,
) -> std::collections::HashMap<SpaceId, Option<UnixTime>> {
    (state.find::<LagKind>(&LAGS_BY_MEMBER, &Key::new(member.as_str())))
        .map(|lag| (lag.space_id.clone(), lag.since))
        .collect()
}

/// Record that the hub tried to take the spaces `ids` of `member` over,
/// which it does not try again while `member` is dark.
pub(super) fn record_tried(tx: &Write<'_>, member: &MemberId, ids: &[SpaceId]) {
    for id in ids {
        let tried = DarkSpace {
            space_id: id.clone(),
            member_id: member.clone(),
        };
        tx.put(&TriedWriter::new(), tried);
    }
}

/// Record that no machine could take the spaces `ids` of `member`, so the
/// next look tries again.
pub(super) fn forget_tried(tx: &Write<'_>, member: &MemberId, ids: &[SpaceId]) {
    for id in ids {
        tx.remove(
            &TriedWriter::new(),
            &Key::of(&[member.as_str(), id.as_str()]),
        );
    }
}

pub(super) fn dark_members(state: &State) -> HashSet<MemberId> {
    (dark(record::all(state)).into_iter())
        .map(|dark| dark.member)
        .collect()
}

/// A member that went dark, as the hub records it.
#[derive(Debug, PartialEq, Eq)]
struct Dark {
    member: MemberId,
    dark_at: UnixTime,
    /// How long after it goes dark the hub takes its spaces over, as it
    /// last said.
    takeover_after_minutes: Option<u32>,
}

/// The members of `rows` that are dark.
fn dark<'a>(members: impl IntoIterator<Item = &'a record::HubMember>) -> Vec<Dark> {
    (members.into_iter())
        .filter_map(|member| {
            Some(Dark {
                dark_at: member.stored.dark_at?,
                takeover_after_minutes: member.stored.takeover_after_minutes,
                member: member.id.clone(),
            })
        })
        .collect()
}

/// When `member` went dark, none while it is not dark.
pub(crate) fn dark_at(state: &State, member: &MemberId) -> Option<UnixTime> {
    record::stored(state, member).and_then(|stored| stored.dark_at)
}

/// Forget that `member` went dark, restarts or was refused, as once its
/// link opened or the hub revoked it.
pub(crate) fn forget(tx: &Write<'_>, member: &MemberId) -> Result<()> {
    record::update(tx, member, |stored| {
        stored.dark_at = None;
        stored.restart = None;
        stored.refused = None;
    })?;
    forget_lags(tx, member)
}

/// Forget what `member` reported going dark and what the hub tried of its
/// spaces.
fn forget_lags(tx: &Write<'_>, member: &MemberId) -> Result<()> {
    forget_lags_and_busy(tx, member);
    let tried: Vec<SpaceId> = tried_of(&tx.state(), member).into_iter().collect();
    forget_tried(tx, member, &tried);
    Ok(())
}

/// Count the package of the space `id` that `member` sent as current when
/// it began to arrive, at `arrived_at`, no earlier than its notice that it
/// goes dark. Both times are by the hub's clock, so a machine whose clock
/// differs still catches up: it builds the packages it sends as it goes
/// dark after the notice.
pub(super) fn caught_up(
    tx: &Write<'_>,
    member: &MemberId,
    id: &SpaceId,
    arrived_at: UnixTime,
) -> Result<()> {
    if catches_up(dark_at(&tx.state(), member), arrived_at) {
        forget_lag(tx, member, id)?;
    }
    Ok(())
}

/// Forget that `member`'s space `id` lags behind its last package.
fn forget_lag(tx: &Write<'_>, member: &MemberId, id: &SpaceId) -> Result<()> {
    let key = Key::new(id.as_str());
    let state = tx.state();
    if (state.get::<LagKind>(&key)).is_some_and(|lag| &lag.member_id == member) {
        tx.remove(&LagWriter::new(), &key);
    }
    Ok(())
}

/// Whether a package that began to arrive at `arrived_at` catches its
/// space up for a machine that went dark at `dark_at`, none for one that is
/// not dark.
fn catches_up(dark_at: Option<UnixTime>, arrived_at: UnixTime) -> bool {
    dark_at.is_some_and(|dark_at| arrived_at >= dark_at)
}

pub(crate) mod refusals;
pub(crate) mod restarts;
mod silence;
mod taking_over;
#[cfg(test)]
mod tests;
