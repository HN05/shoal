use std::time::Duration;

use anyhow::Result;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::member_ids::MemberId;
use shoal_store::State;

use crate::{Hub, members::record, time::UnixTime};

const WINDOW: Duration = Duration::from_secs(10 * 60);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "state", rename_all = "snake_case")]
pub(crate) enum PlannedRestart {
    Announced {
        since: UnixTime,
    },
    Away {
        since: UnixTime,
        dropped_at: UnixTime,
        at_risk: bool,
    },
}

impl PlannedRestart {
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

    /// The hub's restart ends
    /// the link before the hub hears of it, so the drop counts from now.
    pub(crate) fn switched(at: UnixTime, at_risk: bool) -> Self {
        Self::Away {
            since: at,
            dropped_at: at,
            at_risk,
        }
    }

    pub(crate) fn window_ends(&self) -> Option<UnixTime> {
        match self {
            Self::Announced { .. } => None,
            Self::Away { dropped_at, .. } => Some(*dropped_at + WINDOW),
        }
    }

    pub(super) fn dark_at(&self, now: UnixTime) -> Option<UnixTime> {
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

pub(super) fn of(state: &State, member: &MemberId) -> Option<PlannedRestart> {
    record::stored(state, member).and_then(|stored| stored.restart)
}

pub(crate) fn window_ends(state: &State, member: &MemberId) -> Option<UnixTime> {
    of(state, member).and_then(|restart| restart.window_ends())
}

impl Hub {
    pub(crate) async fn hear_restarting(&self, member: &MemberId) -> Result<()> {
        let (member, since) = (member.clone(), UnixTime::now());
        let restart = PlannedRestart::Announced { since };
        let recorded = (self.store)
            .write(move |tx| record::update(tx, &member, |stored| stored.restart = Some(restart)));
        recorded.await.map(drop)
    }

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
}

#[cfg(test)]
mod tests;
