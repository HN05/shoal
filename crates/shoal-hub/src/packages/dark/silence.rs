//! When an absence that a machine announced no end of counts as going
//! dark: a planned restart whose window ended, or proven refusals that
//! stopped coming.
use std::collections::HashSet;

use anyhow::Result;
use shoal_ids::member_ids::MemberId;
use shoal_protocol::hub::dark::Lagging;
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

/// When the member the hub records as `stored` went dark as of `moment`,
/// from an absence it announced no end of: its planned restart's drop, as
/// [`super::PlannedRestart`] says, or its proven refusals' silence, as
/// [`super::ProvenRefusals`] says. None while it is dark already, or
/// while neither counts as going dark.
pub(super) fn dark_since(stored: &StoredMember, moment: Moment) -> Option<UnixTime> {
    if stored.dark_at.is_some() {
        return None;
    }
    let restart = (stored.restart).and_then(|restart| restart.dark_at(moment.now));
    restart.or_else(|| (stored.refused).and_then(|refused| refused.dark_at(moment)))
}

/// The members whose silence counts as going dark at `moment`.
fn darkening(state: &State, moment: Moment) -> HashSet<MemberId> {
    (record::all(state))
        .filter(|member| dark_since(&member.stored, moment).is_some())
        .map(|member| member.id.clone())
        .collect()
}

/// Record `member` as gone dark from when its silence began, its packages
/// lacking what `lagging` says, once that silence counts as going dark at
/// `moment`. Its proven refusals then ended.
fn darken(tx: &Write<'_>, member: &MemberId, moment: Moment, lagging: &[Lagging]) -> Result<()> {
    let state = tx.state();
    let Some(at) = record::stored(&state, member).and_then(|stored| dark_since(stored, moment))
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
            .map(|member| {
                let lagging = super::reported_lags(&directory, &member);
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
