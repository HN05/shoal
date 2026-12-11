use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{Forwarding, Lifetime, Target};
use crate::hub::pairing::PairingCode;

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum HubMethod {
    /// A new pairing code from the hub. Answers with
    /// [`super::Body::Pairing`].
    PairHub,
    /// Join the hub this machine reaches `via`, under `name`, or its host
    /// name. Answers with [`super::Body::Membership`].
    JoinHub {
        via: JoinVia,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
    },
    /// Leave the hub, revoking this machine's credential there. Answers
    /// with [`super::Body::LeftHub`].
    LeaveHub,
    /// The hub's listener and members. Answers with
    /// [`super::Body::HubOverview`].
    HubMembers,
    /// `shoal update`: on a machine joined to a hub, have the hub install
    /// the latest release, or exactly `version`. Answers with
    /// [`super::Body::Updating`].
    UpdateHub {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        version: Option<String>,
    },
    /// Revoke what `target` names: a device by its ID, a client by its
    /// origin or app ID, else a machine by its number, name or ID. Answers
    /// with [`super::Body::NetworkRevoked`].
    Revoke { target: String },
    /// Rename the member `member` names by ID or name to `name`. Answers
    /// with [`super::Body::HubRenamed`].
    RenameHubMember { member: String, name: String },
    /// Long-lived, on the hub's machine: register the caller as the placer
    /// an `external` placement policy asks, in place of the one before,
    /// until it hangs up. Answers with [`super::Body::Ok`], then each
    /// start to place as [`super::Body::PlacementAsked`].
    ServePlacement,
    /// The placer's placement of the snapshot `number`, which the hub
    /// waits for briefly. Answers with [`super::Body::Ok`].
    AnswerPlacement {
        number: u64,
        placement: crate::placement::Placement,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum JoinVia {
    Code(PairingCode),
    /// A command whose standard input and output relay the hub daemon's
    /// socket.
    Command(Vec<String>),
}

impl HubMethod {
    pub(super) fn reads_only(&self) -> bool {
        match self {
            Self::HubMembers => true,
            Self::PairHub
            | Self::JoinHub { .. }
            | Self::LeaveHub
            | Self::UpdateHub { .. }
            | Self::Revoke { .. }
            | Self::RenameHubMember { .. }
            | Self::ServePlacement
            | Self::AnswerPlacement { .. } => false,
        }
    }

    pub(super) fn repeatable(&self) -> bool {
        match self {
            Self::HubMembers => true,
            Self::PairHub
            | Self::JoinHub { .. }
            | Self::LeaveHub
            | Self::UpdateHub { .. }
            | Self::Revoke { .. }
            | Self::RenameHubMember { .. }
            | Self::ServePlacement
            | Self::AnswerPlacement { .. } => false,
        }
    }
}

impl HubMethod {
    pub fn lifetime(&self) -> Lifetime {
        match self {
            Self::ServePlacement => Lifetime::Open,
            Self::PairHub
            | Self::JoinHub { .. }
            | Self::LeaveHub
            | Self::HubMembers
            | Self::UpdateHub { .. }
            | Self::Revoke { .. }
            | Self::RenameHubMember { .. }
            | Self::AnswerPlacement { .. } => Lifetime::Reply,
        }
    }

    pub fn forwarding(&self) -> Forwarding {
        match self {
            Self::PairHub
            | Self::JoinHub { .. }
            | Self::LeaveHub
            | Self::HubMembers
            | Self::UpdateHub { .. }
            | Self::Revoke { .. }
            | Self::RenameHubMember { .. }
            | Self::ServePlacement
            | Self::AnswerPlacement { .. } => Forwarding::Never,
        }
    }

    pub fn target(&self) -> Option<Target<'_>> {
        match self {
            Self::PairHub
            | Self::JoinHub { .. }
            | Self::LeaveHub
            | Self::HubMembers
            | Self::UpdateHub { .. }
            | Self::Revoke { .. }
            | Self::RenameHubMember { .. }
            | Self::ServePlacement
            | Self::AnswerPlacement { .. } => None,
        }
    }
}
