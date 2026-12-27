use crate::{alerts::MarkedOn, references::WrittenIn, space_names::SpaceSelector};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{delivery_ids::DeliveryId, space_ids::SpaceId};

use super::{Forwarding, Lifetime, Target};

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AlertMethod {
    /// The alerts for `to`, oldest first: the oldest unread ones when
    /// `unread_only`, so a backlog is shown in order across calls, otherwise
    /// the newest `limit`.
    ListAlerts {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        recorded_on: Option<crate::hub::Location>,
        to: AlertsFor,
        unread_only: bool,
        limit: u32,
    },
    /// Mark exactly these alerts read: `alerts` of this machine's, and
    /// `elsewhere` the user's that each other machine keeps, by its ID.
    /// Two machines' alerts may share a number until the hub renumbers one.
    MarkAlertsRead {
        alerts: Vec<crate::alerts::MarkedAlert>,
        #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
        elsewhere: std::collections::BTreeMap<
            shoal_ids::member_ids::MemberId,
            Vec<crate::alerts::MarkedAlert>,
        >,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        on: Option<MarkedOn>,
    },
    ClearAlerts,
    /// Long-lived: the user's unread alerts on every machine that `after`
    /// has not passed, then new ones as they come, oldest first, each as a
    /// [`super::Body::Alert`] response. Each is marked read on delivery
    /// unless `keep_unread`.
    WatchAlerts {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        recorded_on: Option<crate::hub::Location>,
        keep_unread: bool,
        after: crate::alerts::AlertCursor,
    },
    SendAlert {
        to: AlertTarget,
        /// The space the user acts as, as a session in it that Shoal did not
        /// start does; a scoped caller always acts as its own.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        from: Option<SpaceSelector>,
        #[serde(default, skip_serializing_if = "WrittenIn::is_default")]
        written_in: WrittenIn,
        message: String,
        /// Files to send with it by absolute path, which the daemon copies.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        attachments: Vec<crate::files::NewFile>,
        /// Whether it starts its recipients' next turn, rather than waiting
        /// for their next activity.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        wake: bool,
    },
    /// The caller's agent sends its turn's final message as an alert to
    /// `to` once the turn ends, with copies of `attachments` made then;
    /// answered with the mark and the one it replaced.
    AlertInChat {
        to: AlertTarget,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        attachments: Vec<crate::files::NewFile>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        wake: bool,
    },
    /// From the machine that numbers the alert `copy` stands for: keep the
    /// copy for the members `spaces` of its set, which this machine has.
    SendCopy {
        copy: crate::alerts::AlertCopy,
        spaces: Vec<SpaceId>,
        message: String,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        wake: bool,
    },
    /// From the machine that sent a copy by `delivery`: withdraw it for each
    /// recipient here that has not read it.
    WithdrawCopy {
        delivery: DeliveryId,
    },
    /// From `machine`, which keeps the copy this machine sent by `delivery`:
    /// nobody there has it unread, and `read_by` read it.
    ReturnCopy {
        delivery: DeliveryId,
        machine: shoal_ids::member_ids::MemberId,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        read_by: Vec<crate::alerts::AlertRecipient>,
    },
    /// Withdraw an alert for every recipient that has not read it, or for
    /// the one that `shown` or `space` names.
    WithdrawAlert {
        id: i64,
        /// Where a list showed the alert, which the withdrawal then takes
        /// alone, on the machine that keeps it, in place of `space`: a hub
        /// may since have given its number to another.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        shown: Option<crate::alerts::ShownAlert>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        space: Option<SpaceSelector>,
        /// The space the user acts as, as a session in it that Shoal did not
        /// start does; a scoped caller always acts as its own.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        from: Option<SpaceSelector>,
    },
}

impl AlertMethod {
    pub fn lifetime(&self) -> Lifetime {
        match self {
            Self::WatchAlerts { .. } => Lifetime::Open,
            Self::ListAlerts { .. }
            | Self::MarkAlertsRead { .. }
            | Self::ClearAlerts
            | Self::SendAlert { .. }
            | Self::AlertInChat { .. }
            | Self::SendCopy { .. }
            | Self::WithdrawCopy { .. }
            | Self::ReturnCopy { .. }
            | Self::WithdrawAlert { .. } => Lifetime::Reply,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AlertsFor {
    User,
    Space { space: SpaceSelector },
    Every,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AlertTarget {
    /// Up from the caller's space: to its coordinator, the agent of the
    /// nearest space above with an agent, or else the user.
    Up,
    Space {
        space: SpaceSelector,
    },
    /// The members of a set of spaces, as the sender resolved and
    /// confirmed it: one alert that each receives, but the sender's own
    /// space.
    Spaces {
        spaces: Vec<SpaceSelector>,
    },
}

impl AlertMethod {
    pub(super) fn reads_only(&self) -> bool {
        match self {
            Self::ListAlerts { .. } => true,
            Self::MarkAlertsRead { .. }
            | Self::ClearAlerts
            | Self::WatchAlerts { .. }
            | Self::SendAlert { .. }
            | Self::AlertInChat { .. }
            | Self::SendCopy { .. }
            | Self::WithdrawCopy { .. }
            | Self::ReturnCopy { .. }
            | Self::WithdrawAlert { .. } => false,
        }
    }

    pub(super) fn repeatable(&self) -> bool {
        match self {
            Self::ListAlerts { .. } => true,
            Self::WatchAlerts { keep_unread, .. } => *keep_unread,
            Self::MarkAlertsRead { .. }
            | Self::ClearAlerts
            | Self::SendAlert { .. }
            | Self::AlertInChat { .. }
            | Self::SendCopy { .. }
            | Self::WithdrawCopy { .. }
            | Self::ReturnCopy { .. }
            | Self::WithdrawAlert { .. } => false,
        }
    }
}

impl AlertMethod {
    /// A message or a withdrawal goes to the recipient's machine, and a
    /// message waits for it while it is offline. The user's alerts stay
    /// here, since every machine keeps the other machines' copies.
    /// So does a copy of an alert to a set, its withdrawal and its return,
    /// in the order they were sent.
    pub fn forwarding(&self) -> Forwarding {
        match self {
            Self::SendAlert { .. }
            | Self::SendCopy { .. }
            | Self::WithdrawCopy { .. }
            | Self::ReturnCopy { .. } => Forwarding::Queued,
            Self::ListAlerts { .. } | Self::WithdrawAlert { .. } | Self::MarkAlertsRead { .. } => {
                Forwarding::Online
            }
            Self::AlertInChat { .. } | Self::ClearAlerts | Self::WatchAlerts { .. } => {
                Forwarding::Never
            }
        }
    }

    pub fn target(&self) -> Option<Target<'_>> {
        match self {
            Self::ListAlerts {
                to: AlertsFor::Space { space },
                ..
            }
            | Self::SendAlert {
                to: AlertTarget::Space { space },
                ..
            }
            | Self::WithdrawAlert {
                space: Some(space),
                shown: None,
                ..
            }
            | Self::MarkAlertsRead {
                on: Some(MarkedOn::Space(space)),
                ..
            } => Some(Target::Space(space)),
            // It marks the caller's own agent's turn, whose alert goes out
            // once the turn ends.
            Self::AlertInChat { .. } => None,
            Self::ListAlerts { .. }
            | Self::SendAlert { .. }
            | Self::SendCopy { .. }
            | Self::WithdrawCopy { .. }
            | Self::ReturnCopy { .. }
            // One that a list showed acts on the machine that listed it,
            // which the space may have left since.
            | Self::WithdrawAlert { .. }
            | Self::MarkAlertsRead { .. }
            | Self::ClearAlerts
            | Self::WatchAlerts { .. } => None,
        }
    }
}
