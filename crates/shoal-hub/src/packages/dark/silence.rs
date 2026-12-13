use std::{collections::HashMap, time::Duration};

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

/// The hub looks every minute while it runs.
const DEAF_GAP: Duration = Duration::from_secs(2 * 60);

/// The hub hears no machine while it is not the hub or does not run.
#[derive(Debug, Clone, Copy)]
pub(super) struct Moment {
    pub now: UnixTime,
    pub listening_since: UnixTime,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Listening {
    since: UnixTime,
    looked_at: UnixTime,
}

impl Listening {
    pub(super) fn looks(before: Option<Self>, now: UnixTime) -> Self {
        let since = (before)
            .filter(|before| now < before.looked_at + DEAF_GAP)
            .map_or(now, |before| before.since);
        Self {
            since,
            looked_at: now,
        }
    }

    pub(super) fn moment(self) -> Moment {
        Moment {
            now: self.looked_at,
            listening_since: self.since,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Darkening {
    pub at: UnixTime,
    pub unsent: Unsent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Unsent {
    /// A planned restart's drop ends the member's reports as its silence
    /// begins.
    Reported,
    /// A refused member works on while the hub takes none of its packages.
    Since(Option<UnixTime>),
}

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

fn listed_on(directory: &Directory, member: &MemberId) -> Vec<SpaceId> {
    (directory.spaces.iter())
        .filter(|listed| &listed.machine == member)
        .map(|listed| listed.space.id.clone())
        .collect()
}

fn darkening(state: &State, moment: Moment) -> HashMap<MemberId, Unsent> {
    (record::all(state))
        .filter_map(|member| {
            let darkening = dark_since(&member.stored, moment)?;
            Some((member.id.clone(), darkening.unsent))
        })
        .collect()
}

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
