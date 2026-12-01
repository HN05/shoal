//! The user's unread alerts, such as why a push the user approved failed.
use shoal_protocol::alerts::{Alert, AlertKind};

use crate::{Model, time::ago};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlertView {
    pub kind: AlertKind,
    /// The space it is about, by its name.
    pub space: Option<String>,
    /// The other machine that keeps it, by its name; none for this one's.
    pub machine: Option<String>,
    pub text: String,
    /// How long ago it came, such as `5m`.
    pub time: String,
}

/// The unread alerts to the user, newest first. Each machine numbers its
/// own alerts, so they order by when they came, then by machine and number.
/// Alerts to agents show in their space's timeline instead.
pub(crate) fn alerts(model: &Model) -> Vec<AlertView> {
    let mut alerts: Vec<&Alert> = (model.replica.alerts())
        .filter(|alert| alert.recipient.is_none() && !alert.read)
        .collect();
    alerts.sort_by_key(|alert| {
        let machine = alert.machine.as_ref().map(|machine| machine.id.to_string());
        std::cmp::Reverse((alert.created_at, machine, alert.seq))
    });
    (alerts.into_iter())
        .map(|alert| AlertView {
            kind: alert.kind,
            space: alert.space.as_ref().map(ToString::to_string),
            machine: alert.machine.as_ref().map(|machine| machine.name.clone()),
            text: alert.message.clone(),
            time: ago(alert.created_at, model.now),
        })
        .collect()
}

#[cfg(test)]
mod tests;
