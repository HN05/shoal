use std::collections::HashSet;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;
use shoal_states::states;

use crate::{
    model::{RemovedSpace, Space},
    time::UnixTime,
};

/// The package the hub keeps of a space whose machine is offline: the
/// space as the package records it, and when its machine built it, so
/// what changed after is not in it.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct KeptPackage {
    pub record: RemovedSpace,
    pub remote_url: Option<String>,
    pub built_at: UnixTime,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Leaving {
    /// Its user walked away, or it sleeps once they did, so the hub's own
    /// machine, whose daemon the hub needs to place them, hands nothing
    /// over.
    Away,
    /// Its user paused it, and its daemon keeps running, so the hub's own
    /// machine hands over too.
    Paused,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Handing(pub HashSet<SpaceId>);

impl Handing {
    pub fn takes(&self, space: &Space) -> bool {
        self.0.contains(&space.id)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "to", content = "decision", rename_all = "snake_case")]
pub enum Destination {
    Machine(super::placement::Decision),
    /// No machine can take it now, so the hub keeps its package until one
    /// that can launch its agent connects or has room.
    Hub,
}

impl Destination {
    pub fn of(decision: Option<super::placement::Decision>) -> Self {
        decision.map_or(Self::Hub, Self::Machine)
    }
}

/// The hub's record of a space's hand-over from one machine, which a
/// placement starts and that machine's release names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct HandoverId(pub i64);

/// Where the hub sends a space a machine hands over, under the hand-over
/// whose placement chose it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct HandoverPlacement {
    pub handover: HandoverId,
    pub destination: Destination,
}

#[derive(Debug)]
pub enum Handed {
    Went(Destination),
    /// It may go where the destination says: its machine left it to the
    /// hub, whose acknowledgement did not come in time, so it keeps no
    /// restore there either.
    Unconfirmed(Destination),
    Stayed(String),
}

impl Handed {
    /// Whether its machine left it to the hub, so it keeps no restore
    /// there, whether or not the hub confirmed it.
    pub fn left(&self) -> bool {
        matches!(self, Self::Went(_) | Self::Unconfirmed(_))
    }
}

states! {
    Departure {
        HandedOver => "handed_over",
        WentDark => "went_dark",
    }
}
