use shoal_protocol::alerts::{
    Alert, AlertCursor, Cleared, ListedOn, MarkedAlert, MarkedOn, Sent, ShownAlert, Withdrawn,
};

use shoal_protocol::hub::Location;
use std::collections::BTreeMap;

use anyhow::{Context, Result};
use shoal_ids::member_ids::MemberId;

use tokio::io::BufReader;

use crate::connection::Stream;

use crate::connection::{
    Daemon, Prepared, open_buffered, pages, reconnect, request, stream_closed,
};
use shoal_protocol::references::WrittenIn;
use shoal_protocol::space_names::SpaceSelector;
use shoal_protocol::{
    chat_marks::ChatMarked,
    files::NewFile,
    protocol::{self, AlertMethod, AlertTarget, AlertsFor, Response},
};

/// The alerts for `to`: the oldest unread ones when `unread_only`, else the
/// newest `limit`, oldest first.
pub async fn list(
    daemon: &impl Daemon,
    to: AlertsFor,
    unread_only: bool,
    limit: u32,
) -> Result<Vec<Alert>> {
    list_from(daemon, to, unread_only, limit, None).await
}

pub async fn list_from(
    daemon: &impl Daemon,
    to: AlertsFor,
    unread_only: bool,
    limit: u32,
    recorded_on: Option<Location>,
) -> Result<Vec<Alert>> {
    let method = AlertMethod::ListAlerts {
        recorded_on,
        to,
        unread_only,
        limit,
    };
    pages(daemon, method).await
}

pub async fn mark_read(
    daemon: &impl Daemon,
    alerts: Vec<MarkedAlert>,
    space: SpaceSelector,
) -> Result<()> {
    let method = AlertMethod::MarkAlertsRead {
        alerts,
        elsewhere: Default::default(),
        on: Some(MarkedOn::Space(space)),
    };
    request(daemon, method).await
}

pub async fn mark_shown_read(daemon: &impl Daemon, shown: &[Alert]) -> Result<()> {
    let mut alerts = Vec::new();
    let mut elsewhere: BTreeMap<MemberId, Vec<MarkedAlert>> = BTreeMap::new();
    for alert in shown {
        let marked = MarkedAlert::of(alert);
        match &alert.machine {
            None => alerts.push(marked),
            Some(machine) => elsewhere
                .entry(machine.id.clone())
                .or_default()
                .push(marked),
        }
    }
    let method = AlertMethod::MarkAlertsRead {
        alerts,
        elsewhere,
        on: None,
    };
    request(daemon, method).await
}

/// Mark `shown`, which a listing of a space's alerts answered `listed`
/// showed, read on the machine that answered it, so they do not come back
/// as new; refused once the space left that machine.
pub async fn mark_listed_read(
    daemon: &impl Daemon,
    shown: &[Alert],
    listed: ListedOn,
) -> Result<()> {
    let method = AlertMethod::MarkAlertsRead {
        alerts: shown.iter().map(MarkedAlert::of).collect(),
        elsewhere: Default::default(),
        on: Some(MarkedOn::Listed(listed)),
    };
    request(daemon, method).await
}

/// Mark the alerts that a listing for `to` showed, `shown`, read: a
/// space's on the machine that answered the listing, which the space may
/// have left since, and the user's where each is kept.
pub async fn mark_listing_read(
    daemon: &impl Daemon,
    to: &AlertsFor,
    shown: &[Alert],
) -> Result<()> {
    match listed_on(to, shown) {
        Some(listed) => mark_listed_read(daemon, shown, listed).await,
        None => mark_shown_read(daemon, shown).await,
    }
}

/// Where a listing for `to` that `shown` was answered, for one of a
/// space's alerts: the space by the ID they name, which a later space never
/// takes, as its number may, and the machine that answered.
fn listed_on(to: &AlertsFor, shown: &[Alert]) -> Option<ListedOn> {
    match to {
        AlertsFor::Space { .. } => shown.first().and_then(ListedOn::of),
        AlertsFor::User | AlertsFor::Every => None,
    }
}

pub async fn clear(daemon: &impl Daemon) -> Result<Cleared> {
    request(daemon, AlertMethod::ClearAlerts).await
}

/// Send `message`, written where `written_in` says, to `to`, acting as the
/// space `from`, starting its recipients' next turn when it `wake`s.
pub fn send(
    to: AlertTarget,
    from: Option<SpaceSelector>,
    written_in: WrittenIn,
    message: String,
    attachments: Vec<NewFile>,
    wake: bool,
) -> Prepared<Sent> {
    Prepared::new(AlertMethod::SendAlert {
        to,
        from,
        written_in,
        message,
        attachments,
        wake,
    })
}

pub fn send_in_chat(
    to: AlertTarget,
    attachments: Vec<NewFile>,
    wake: bool,
) -> Prepared<ChatMarked> {
    Prepared::new(AlertMethod::AlertInChat {
        to,
        attachments,
        wake,
    })
}

pub async fn withdraw(
    daemon: &impl Daemon,
    id: i64,
    shown: Option<ShownAlert>,
    space: Option<SpaceSelector>,
    from: Option<SpaceSelector>,
) -> Result<Withdrawn> {
    let method = AlertMethod::WithdrawAlert {
        id,
        shown,
        space,
        from,
    };
    request(daemon, method).await
}

/// The user's alerts, this machine's and the other joined machines', as
/// they come, past where the watch stands, across daemon restarts. The
/// daemon marks each read as it delivers it unless the watch keeps them
/// unread.
pub struct Watch {
    stream: BufReader<Stream>,
    keep_unread: bool,
    recorded_on: Option<Location>,
    delivered: AlertCursor,
}

impl Watch {
    pub async fn start(
        daemon: &impl Daemon,
        keep_unread: bool,
        after: AlertCursor,
    ) -> Result<Self> {
        Self::from_machine(daemon, keep_unread, after, None).await
    }

    pub async fn from_machine(
        daemon: &impl Daemon,
        keep_unread: bool,
        after: AlertCursor,
        recorded_on: Option<Location>,
    ) -> Result<Self> {
        let method = watch(keep_unread, after.clone(), recorded_on.clone());
        let (stream, body) = open_buffered(daemon, method).await?;
        <()>::try_from(body)?;
        Ok(Self {
            stream,
            keep_unread,
            recorded_on,
            delivered: after,
        })
    }

    pub fn delivered(&self) -> &AlertCursor {
        &self.delivered
    }

    pub async fn next(&mut self, daemon: &impl Daemon) -> Result<Alert> {
        loop {
            let response: Response = match protocol::read(&mut self.stream).await {
                Ok(response) => response,
                Err(error) if stream_closed(&error) => {
                    let (keep_unread, after) = (self.keep_unread, self.delivered.clone());
                    let (stream, body) = reconnect(daemon, || {
                        watch(keep_unread, after.clone(), self.recorded_on.clone())
                    })
                    .await?;
                    <()>::try_from(body)?;
                    self.stream = stream;
                    continue;
                }
                Err(error) => return Err(error).context("daemon closed the alert stream"),
            };
            let alert = Alert::try_from(response.body)?;
            self.delivered.deliver(&alert);
            return Ok(alert);
        }
    }
}

fn watch(keep_unread: bool, after: AlertCursor, recorded_on: Option<Location>) -> AlertMethod {
    AlertMethod::WatchAlerts {
        keep_unread,
        after,
        recorded_on,
    }
}

#[cfg(test)]
mod tests;
