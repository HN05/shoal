//! The hub's record of a machine's planned restart, from its notice until
//! its link opens again, and the window that counts the link's end as
//! silence.
use std::{collections::HashSet, time::Duration};

use anyhow::Result;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::member_ids::MemberId;
use shoal_protocol::hub::dark::Lagging;
use shoal_store::{State, Write};

use crate::{Hub, daemon::Daemon, members::record, time::UnixTime};

/// How long after its link dropped the hub waits for a machine that
/// announced a restart. One that does not come back by then counts as
/// gone dark from the drop, when its last report said it was at risk.
const WINDOW: Duration = Duration::from_secs(10 * 60);

/// A machine's planned restart.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "state", rename_all = "snake_case")]
pub(crate) enum PlannedRestart {
    /// Its notice arrived `since`, and its link is still open.
    Announced { since: UnixTime },
    /// Its link dropped at `dropped_at` after the notice, while its last
    /// report said whether it was `at_risk`.
    Away {
        since: UnixTime,
        dropped_at: UnixTime,
        at_risk: bool,
    },
}

impl PlannedRestart {
    /// The restart once its link dropped at `at`, while the machine's last
    /// report said whether it was `at_risk`.
    pub(super) fn dropped(self, at: UnixTime, at_risk: bool) -> Self {
        match self {
            Self::Announced { since } => Self::Away {
                since,
                dropped_at: at,
                at_risk,
            },
            away @ Self::Away { .. } => away,
        }
    }

    /// The restart of a machine the hub told to switch to its rollout's
    /// release at `at`, as the hub's own restart ends its link, while its
    /// last report said whether it was `at_risk`. The hub's restart ends
    /// the link before the hub hears of it, so the drop counts from now.
    pub(crate) fn switched(at: UnixTime, at_risk: bool) -> Self {
        Self::Away {
            since: at,
            dropped_at: at,
            at_risk,
        }
    }

    /// When its window ends: [`WINDOW`] after its link dropped, none
    /// while the link is open.
    pub(crate) fn window_ends(&self) -> Option<UnixTime> {
        match self {
            Self::Announced { .. } => None,
            Self::Away { dropped_at, .. } => Some(*dropped_at + WINDOW),
        }
    }

    /// When the machine went dark, as of `now`: at its drop, once the
    /// window ended for a machine at risk; none otherwise.
    fn dark_at(&self, now: UnixTime) -> Option<UnixTime> {
        match self {
            Self::Away {
                dropped_at,
                at_risk: true,
                ..
            } if now >= *dropped_at + WINDOW => Some(*dropped_at),
            _ => None,
        }
    }
}

/// The planned restart of `member`, none without one.
pub(super) fn of(state: &State, member: &MemberId) -> Option<PlannedRestart> {
    record::stored(state, member).and_then(|stored| stored.restart)
}

/// When the window of `member`'s planned restart ends, none without one
/// or while its link is open.
pub(crate) fn window_ends(state: &State, member: &MemberId) -> Option<UnixTime> {
    of(state, member).and_then(|restart| restart.window_ends())
}

/// The members whose planned restart counts as going dark by `now`, as
/// [`PlannedRestart::dark_at`] says, which the store records as not dark
/// yet.
fn darkening(state: &State, now: UnixTime) -> HashSet<MemberId> {
    (record::all(state))
        .filter(|member| member.stored.dark_at.is_none())
        .filter(|member| {
            (member.stored.restart).is_some_and(|restart| restart.dark_at(now).is_some())
        })
        .map(|member| member.id.clone())
        .collect()
}

/// Record `member` as gone dark from its planned restart's drop, its
/// packages lacking what `lagging` says, once that restart counts as going
/// dark by `now` and it is not dark yet.
fn darken(tx: &Write<'_>, member: &MemberId, now: UnixTime, lagging: &[Lagging]) -> Result<()> {
    let state = tx.state();
    let dark_at = of(&state, member).and_then(|restart| restart.dark_at(now));
    match (dark_at, super::dark_at(&state, member)) {
        (Some(at), None) => super::record(tx, member, at, (lagging, &[])),
        _ => Ok(()),
    }
}

impl Hub {
    /// As the hub: take `member`'s notice that its daemon restarts now, so
    /// the end of its link counts as silence.
    pub(crate) async fn hear_restarting(&self, member: &MemberId) -> Result<()> {
        let (member, since) = (member.clone(), UnixTime::now());
        let restart = PlannedRestart::Announced { since };
        let recorded = (self.store)
            .write(move |tx| record::update(tx, &member, |stored| stored.restart = Some(restart)));
        recorded.await.map(drop)
    }

    /// As the hub: count the absence of each of `members`, which it told to
    /// switch with its own restart, as a planned restart from now.
    pub(crate) async fn hear_switching(&self, members: &[MemberId]) -> Result<()> {
        let now = UnixTime::now();
        let restarts: Vec<(MemberId, PlannedRestart)> = (members.iter())
            .map(|member| {
                let at_risk = self.capacities.at_risk(member);
                (member.clone(), PlannedRestart::switched(now, at_risk))
            })
            .collect();
        (self.store)
            .write(move |tx| {
                for (member, restart) in &restarts {
                    record::update(tx, member, |stored| stored.restart = Some(*restart))?;
                }
                Ok(())
            })
            .await
    }

    /// As the hub: record each machine whose planned restart counts as
    /// going dark by `now` as gone dark from its drop.
    pub(super) async fn darken_restarts(&self, daemon: &dyn Daemon, now: UnixTime) -> Result<()> {
        let members = darkening(&self.store.state(), now);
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
                    darken(tx, member, now, lagging)?;
                }
                Ok(())
            })
            .await
    }
}

#[cfg(test)]
mod tests;
