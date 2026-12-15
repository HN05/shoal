use shoal_protocol::alerts::{Alert, AlertKind};

use super::Action;
use crate::{Model, Msg, time::ago};

#[derive(Debug, Clone)]
pub struct AlertView {
    pub kind: AlertKind,
    pub space: Option<String>,
    pub machine: Option<String>,
    pub text: String,
    pub time: String,
    /// Shows the alert's space, while the replica holds it.
    pub open: Option<Action>,
    pub read: Action,
}

/// The user's unread alerts, without those a mark as read is on its way
/// for. Each machine numbers its own alerts, so they order by when they
/// came, then by machine and number.
pub(crate) fn alerts(model: &Model) -> Vec<AlertView> {
    (unread(model).into_iter())
        .map(|alert| AlertView {
            kind: alert.kind,
            space: alert.space.as_ref().map(ToString::to_string),
            machine: alert.machine.as_ref().map(|machine| machine.name.clone()),
            text: alert.rendered_message(),
            time: ago(alert.created_at, model.now),
            open: open(model, alert),
            read: Action::new("Mark read", Msg::ReadAlerts(vec![alert.clone()])),
        })
        .collect()
}

/// Marks every alert the screen lists as read, where it lists any.
pub(crate) fn read_all(model: &Model) -> Option<Action> {
    let unread: Vec<Alert> = unread(model).into_iter().cloned().collect();
    (!unread.is_empty()).then(|| Action::new("Mark all read", Msg::ReadAlerts(unread)))
}

fn unread(model: &Model) -> Vec<&Alert> {
    let mut alerts: Vec<&Alert> = (model.replica.alerts())
        .filter(|alert| alert.recipient.is_none() && !alert.read)
        .filter(|alert| !model.writes.reads(alert))
        .collect();
    alerts.sort_by_key(|alert| {
        let machine = alert.machine.as_ref().map(|machine| machine.id.to_string());
        std::cmp::Reverse((alert.created_at, machine, alert.seq))
    });
    alerts
}

fn open(model: &Model, alert: &Alert) -> Option<Action> {
    let space = alert.space_id.as_ref()?;
    model.replica.space(space)?;
    Some(Action::new("Open", Msg::SelectSpace(space.clone())))
}

#[cfg(test)]
mod tests;
