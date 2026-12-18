use std::collections::HashSet;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;
use shoal_states::states;

use crate::{
    model::{RemovedSpace, Space},
    time::UnixTime,
};

/// What a returning machine did with its copy of a space another machine
/// took over: what opens the work it kept, for the user to read, and the
/// checkpoint of the space it handed that work on as.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Retired {
    pub opens: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handed_on: Option<HandedOn>,
}

/// What a returning machine's retirement of its copy of a space another
/// machine took over came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Retirement {
    Retired(Retired),
    /// A move under way takes the copy, which stays until the move ends.
    AfterMove,
}

/// The checkpoint `checkpoint` that the machine named `machine` keeps of a
/// space.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct HandedOn {
    pub machine: String,
    pub checkpoint: shoal_ids::checkpoint_numbers::CheckpointNumber,
}

/// The package the hub keeps of a space whose machine is offline: the
/// space as the package records it, and when its machine built it, so
/// what changed after is not in it.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct KeptPackage {
    pub record: RemovedSpace,
    pub remote_url: Option<String>,
    pub built_at: UnixTime,
}

/// What continues a space from its package on another machine: the start
/// its agent would make there, which places it, and the rank its work had,
/// which it keeps in the hub's pool.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PackageStart {
    pub request: crate::placement::snapshot::Request,
    pub rank: crate::rank::CarriedRank,
}

#[cfg(any(test, feature = "test-support"))]
impl PackageStart {
    /// `request` for a new space with no priority, created at the epoch.
    pub fn new_space(request: crate::placement::snapshot::Request) -> Self {
        Self {
            request,
            rank: crate::rank::CarriedRank {
                priority: None,
                tier: crate::rank::Tier::New,
                created_at: UnixTime::from_seconds(0),
            },
        }
    }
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
