use crate::{alerts::MarkedOn, space_names::SpaceSelector};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{Forwarding, Lifetime, Target};

/// Requests about alerts.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AlertMethod {
    /// The alerts for `to`, oldest first: the oldest unread ones when
    /// `unread_only`, so a backlog is shown in order across calls, otherwise
    /// the newest `limit`.
    ListAlerts {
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
        /// The machine that keeps `alerts`, none for this one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        on: Option<MarkedOn>,
    },
    /// Deletes every alert to the user this machine knows of, read or not,
    /// including the other machines'.
    ClearAlerts,
    /// Long-lived: the user's unread alerts on every machine that `after`
    /// has not passed, then new ones as they come, oldest first, each as a
    /// [`super::Body::Alert`] response. Each is marked read on delivery
    /// unless `keep_unread`.
    WatchAlerts {
        keep_unread: bool,
        after: crate::alerts::AlertCursor,
    },
    /// An alert from the caller, answered with where it went.
    SendAlert {
        to: AlertTarget,
        /// The space the user acts as, as a session in it that Shoal did not
        /// start does; a scoped caller always acts as its own.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        from: Option<SpaceSelector>,
        message: String,
        /// Files to send with it by absolute path, which the daemon copies.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        attachments: Vec<crate::files::NewFile>,
    },
    /// The caller's agent sends its turn's final message as an alert to
    /// `to` once the turn ends, with copies of `attachments` made then;
    /// answered with the mark and the one it replaced.
    AlertInChat {
        to: AlertTarget,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        attachments: Vec<crate::files::NewFile>,
    },
    /// Delete the unread alert `id` the caller sent, to the space `space`
    /// when it names one, which finds the alert on that space's machine.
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
            | Self::WithdrawAlert { .. } => Lifetime::Reply,
        }
    }
}

/// Whose alerts a listing reads.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AlertsFor {
    /// The user's.
    User,
    /// Those for the agent of a space.
    Space { space: SpaceSelector },
    /// The user's, as the caller may read them, and those of every space the
    /// caller's scope reaches.
    Every,
}

/// Where an alert goes.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AlertTarget {
    /// Up from the caller's space: to its coordinator, the agent of the
    /// nearest space above with an agent, or else the user.
    Up,
    /// Down to the agent of a space the caller's scope reaches.
    Space { space: SpaceSelector },
    /// Down to every agent the caller's scope reaches but its own, of one
    /// repository when it names one.
    All {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        repository: Option<crate::repository::Selector>,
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
            | Self::WithdrawAlert { .. } => false,
        }
    }
}

impl AlertMethod {
    /// A message or a withdrawal goes to the recipient's machine, and a
    /// message waits for it while it is offline. The user's alerts stay
    /// here, since every machine keeps the other machines' copies.
    pub fn forwarding(&self) -> Forwarding {
        match self {
            Self::SendAlert { .. } => Forwarding::Queued,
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
            // One that a list showed acts on the machine that listed it,
            // which the space may have left since.
            | Self::WithdrawAlert { .. }
            | Self::MarkAlertsRead { .. }
            | Self::ClearAlerts
            | Self::WatchAlerts { .. } => None,
        }
    }
}
