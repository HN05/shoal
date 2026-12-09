use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::member_ids::MemberId;

use crate::alerts::{Alert, MarkedAlert};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AlertsReport {
    /// The spares the hub kept for it that it has not used, smallest
    /// first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub spares: Vec<i64>,
    /// The numbers its alerts took that the hub did not give it: those
    /// above the highest it knew, and every one it had before the hub
    /// numbered its alerts.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unconfirmed: Vec<i64>,
    /// The other numbers its alerts hold: those of the unread ones, which
    /// their senders may still withdraw.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub held: Vec<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub users: Option<UsersAlerts>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum UsersAlerts {
    /// Every one, which replaces what the hub had for it, as a machine
    /// sends once its link opens.
    Whole(Vec<Alert>),
    Changes {
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        changed: Vec<Alert>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        removed: Vec<i64>,
    },
}

/// What the hub writes on the stream a member follows the other machines'
/// alerts to the user on, one JSON line each; every alert names the machine
/// that keeps it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AlertCopies {
    /// Every other machine's, which replace what the member had, as the
    /// stream opens.
    Whole(Vec<Alert>),
    Changed {
        machine: MemberId,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        changed: Vec<Alert>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        removed: Vec<i64>,
    },
    Dropped {
        machine: MemberId,
    },
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AlertNumbering {
    /// The numbers the machine gives its new alerts, smallest first.
    pub spares: Vec<i64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub confirmed: Vec<i64>,
    /// The reported numbers another machine took first, or that a quiet
    /// period holds back, each with the number its alert takes instead.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub renumbered: Vec<AlertRenumbering>,
    #[serde(default, skip_serializing_if = "AlertMarks::is_empty")]
    pub marked: AlertMarks,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AlertMarks {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub read: Vec<MarkedAlert>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub deleted: Vec<MarkedAlert>,
}

impl AlertMarks {
    pub fn is_empty(&self) -> bool {
        self.read.is_empty() && self.deleted.is_empty()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AlertRenumbering {
    pub from: i64,
    pub to: i64,
}
