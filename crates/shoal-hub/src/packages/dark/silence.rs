//! When an absence that a machine announced no end of counts as going
//! dark: a planned restart whose window ended, or proven refusals that
//! stopped coming.
use std::collections::HashMap;

use anyhow::Result;
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_protocol::hub::{dark::Lagging, directory::Directory};
use shoal_store::{State, Write};

use crate::{
    Hub,
    daemon::Daemon,
    members::record::{self, StoredMember},
    time::UnixTime,
};

/// When the hub reads the machines' silence: `now`, and since when it has
/// been the hub, since it hears no machine while it is not.
#[derive(Debug, Clone, Copy)]
pub(super) struct Moment {
    pub now: UnixTime,
    pub hub_since: UnixTime,
}

/// How a silent member goes dark: from when, and what the packages of its
/// spaces lack beside what its last report said.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Darkening {
    pub at: UnixTime,
    pub unsent: Unsent,
}

/// What the packages of a silent member's spaces lack beside what its last
/// report said.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Unsent {
    /// Nothing: its reports ended as its silence began, as a planned
    /// restart's drop ends them.
    Reported,
    /// Every change since its link last opened or ended, none when unknown:
    /// a refused member works on while the hub takes none of its packages.
    Since(Option<UnixTime>),
}

/// How the member the hub records as `stored` went dark as of `moment`,
/// from an absence it announced no end of: its planned restart's drop, as
/// [`super::PlannedRestart`] says, or its proven refusals' silence, as
/// [`super::ProvenRefusals`] says. None while it is dark already, or
/// while neither counts as going dark.
pub(super) fn dark_since(stored: &StoredMember, moment: Moment) -> Option<Darkening> {
    if stored.dark_at.is_some() {
        return None;
    }
    let restart = (stored.restart).and_then(|restart| restart.dark_at(moment.now));
    let restart = restart.map(|at| Darkening {
        at,
        unsent: Unsent::Reported,
    });
    restart.or_else(|| {
        let at = stored.refused?.dark_at(moment)?;
        let unsent = Unsent::Since(stored.last_seen);
        Some(Darkening { at, unsent })
    })
}

/// What the packages of a member's `spaces` lack as it goes dark, from
/// what its last report said, `reported`, and what it sent none of since,
/// `unsent`: each space lags from the earlier of the two, by an unknown
/// lag where either is unknown.
fn lagging(reported: Vec<Lagging>, spaces: Vec<SpaceId>, unsent: Unsent) -> Vec<Lagging> {
    let Unsent::Since(unsent) = unsent else {
        return reported;
    };
    let reported: HashMap<SpaceId, Option<UnixTime>> = (reported.into_iter())
        .map(|lag| (lag.space, lag.since))
        .collect();
    (spaces.into_iter())
        .map(|space| {
            let since = match reported.get(&space) {
                None => unsent,
                Some(since) => since.zip(unsent).map(|(since, unsent)| since.min(unsent)),
            };
            Lagging { space, since }
        })
        .collect()
}

/// The spaces `directory` lists on `member`.
fn listed_on(directory: &Directory, member: &MemberId) -> Vec<SpaceId> {
    (directory.spaces.iter())
        .filter(|listed| &listed.machine == member)
        .map(|listed| listed.space.id.clone())
        .collect()
}

/// The members whose silence counts as going dark at `moment`, with what
/// their packages lack beside what they reported.
fn darkening(state: &State, moment: Moment) -> HashMap<MemberId, Unsent> {
    (record::all(state))
        .filter_map(|member| {
            let darkening = dark_since(&member.stored, moment)?;
            Some((member.id.clone(), darkening.unsent))
        })
        .collect()
}

/// Record `member` as gone dark from when its silence began, its packages
/// lacking what `lagging` says, once that silence counts as going dark at
/// `moment`. Its proven refusals then ended.
fn darken(tx: &Write<'_>, member: &MemberId, moment: Moment, lagging: &[Lagging]) -> Result<()> {
    let state = tx.state();
    let Some(Darkening { at, .. }) =
        record::stored(&state, member).and_then(|stored| dark_since(stored, moment))
    else {
        return Ok(());
    };
    super::record(tx, member, at, (lagging, &[]))?;
    record::update(tx, member, |stored| stored.refused = None).map(drop)
}

impl Hub {
    /// As the hub: record each machine whose silence counts as going dark
    /// at `moment` as gone dark from when it began.
    pub(super) async fn darken_silent_machines(
        &self,
        daemon: &dyn Daemon,
        moment: Moment,
    ) -> Result<()> {
        let members = darkening(&self.store.state(), moment);
        if members.is_empty() {
            return Ok(());
        }
        let directory = self.local_directory(daemon).await?;
        let lags: Vec<(MemberId, Vec<Lagging>)> = (members.into_iter())
            .map(|(member, unsent)| {
                let reported = super::reported_lags(&directory, &member);
                let lagging = lagging(reported, listed_on(&directory, &member), unsent);
                (member, lagging)
            })
            .collect();
        (self.store)
            .write(move |tx| {
                for (member, lagging) in &lags {
                    darken(tx, member, moment, lagging)?;
                }
                Ok(())
            })
            .await
    }
}

#[cfg(test)]
mod tests;
