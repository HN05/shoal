//! The daemon's answers to [`AlertMethod`] requests, who may send them, and
//! what each requires of the space it acts on.
use shoal_daemon_base::callers::reach::{Need, Reading};
use std::sync::Arc;

use anyhow::Result;
use tokio::net::UnixStream;

use super::super::{
    Manager,
    alerts::{Outgoing, users_alerts},
    answer::{Answer, OperationGuard},
    scope::{Caller, Scoped},
    target_checks::{Checked, TargetCheck},
};
use super::acting::acting;
use crate::protocol::{self, AlertMethod, AlertTarget, AlertsFor, Body, Response};
use shoal_protocol::alerts::AlertCursor;
use shoal_protocol::alerts::MarkedAlert;
use shoal_protocol::space_names::SpaceSelector;

pub(super) async fn handle(
    manager: &Arc<Manager>,
    method: AlertMethod,
    caller: &Caller,
) -> Result<Answer> {
    Ok(Answer::Body(match method {
        AlertMethod::WatchAlerts {
            keep_unread,
            after,
            recorded_on,
        } => {
            let manager = manager.clone();
            return Ok(Answer::connection(move |stream, request_id, guard| {
                watch_alerts(
                    stream,
                    request_id,
                    manager,
                    keep_unread,
                    after,
                    recorded_on,
                    guard,
                )
            }));
        }
        AlertMethod::ListAlerts {
            to,
            recorded_on,
            unread_only,
            limit,
        } => {
            // A listing of the most alerts a client asks for need not fit
            // one frame.
            let listed = async {
                let kept = manager.shown_alerts().await?;
                let asked = (to, unread_only, limit);
                (manager.coordination)
                    .listed_alerts(&**manager, caller, asked, recorded_on.as_ref(), kept)
                    .await
            };
            return Ok(Answer::pages(listed.await, Body::Alerts));
        }
        AlertMethod::SendAlert {
            to,
            from,
            written_in,
            message,
            attachments,
            wake,
        } => {
            // A message the user sends an agent is a prompt they submit, to
            // each agent it reaches.
            let to_set = matches!(to, AlertTarget::Spaces { .. });
            if let AlertTarget::Space { space } = &to {
                manager
                    .agents
                    .record_user_interaction(&**manager, caller, space)
                    .await;
            }
            let acting = acting(manager, caller, from).await?;
            if let AlertTarget::Spaces { spaces } = &to {
                super::influences::record_set_message(manager, &acting, spaces).await?;
            }
            let outgoing = Outgoing {
                message,
                written_in,
                attachments,
                wake,
            };
            let sent = (manager.coordination)
                .send_alert(&**manager, &acting, to, outgoing)
                .await?;
            if to_set {
                manager
                    .agents
                    .record_users_message(&**manager, caller, &sent.reached)
                    .await;
            }
            Body::Sent(sent)
        }
        AlertMethod::AlertInChat {
            to,
            attachments,
            wake,
        } => Body::ChatMarked(
            manager
                .spaces
                .mark_chat_alert(&**manager, caller, to, attachments, wake)
                .await?,
        ),
        AlertMethod::WithdrawAlert {
            id,
            shown,
            space,
            from,
        } => {
            let acting = acting(manager, caller, from).await?;
            let withdrawn =
                manager
                    .coordination
                    .withdraw_alert(&**manager, &acting, space.as_ref(), id, shown);
            Body::Withdrawn(withdrawn.await?)
        }
        AlertMethod::SendCopy {
            copy,
            spaces,
            message,
            wake,
        } => {
            let members: Vec<SpaceSelector> = spaces.iter().map(SpaceSelector::id).collect();
            super::influences::record_set_message(manager, caller, &members).await?;
            let outgoing = Outgoing {
                wake,
                ..Outgoing::text(message)
            };
            let sent = (manager.coordination)
                .keep_copy(&**manager, caller, copy, spaces, outgoing)
                .await?;
            manager
                .agents
                .record_users_message(&**manager, caller, &sent.reached)
                .await;
            Body::Sent(sent)
        }
        AlertMethod::WithdrawCopy { delivery } => Body::TakenBack(
            (manager.coordination)
                .withdraw_kept_copy(caller, delivery)
                .await?,
        ),
        AlertMethod::ReturnCopy {
            delivery,
            machine,
            read_by,
        } => {
            (manager.coordination)
                .take_returned_copy(caller, delivery, machine, read_by)
                .await?;
            Body::Ok
        }
        AlertMethod::MarkAlertsRead {
            alerts,
            elsewhere,
            on,
        } => {
            manager
                .coordination
                .mark_alerts_read(&**manager, caller, alerts, elsewhere, on)
                .await?;
            Body::Ok
        }
        AlertMethod::ClearAlerts => {
            Body::Cleared(manager.coordination.clear_users_alerts(&**manager).await?)
        }
    }))
}

impl Checked for AlertMethod {
    fn target_check(&self) -> Option<TargetCheck> {
        match self {
            Self::ListAlerts { .. }
            | Self::MarkAlertsRead { .. }
            | Self::ClearAlerts
            | Self::WatchAlerts { .. }
            | Self::SendAlert { .. }
            | Self::AlertInChat { .. }
            | Self::SendCopy { .. }
            | Self::WithdrawCopy { .. }
            | Self::ReturnCopy { .. }
            | Self::WithdrawAlert { .. } => None,
        }
    }
}

/// Reading, clearing and watching the user's alerts is the `notifications`
/// permission's, and a scoped process sends alerts down only to the spaces
/// below its own; the handlers narrow the other requests to what the
/// caller's scope reaches.
impl Scoped for AlertMethod {
    async fn scope(
        &mut self,
        manager: &Manager,
        caller: &Caller,
    ) -> Result<Option<&mut SpaceSelector>> {
        // A scoped caller sends and withdraws as its own space.
        if let AlertMethod::SendAlert { from, .. } | AlertMethod::WithdrawAlert { from, .. } = self
        {
            *from = None;
        }
        Ok(match self {
            AlertMethod::ListAlerts {
                to: AlertsFor::Space { space },
                ..
            } => Some(space),
            AlertMethod::ListAlerts {
                to: AlertsFor::User,
                ..
            }
            | AlertMethod::ClearAlerts
            | AlertMethod::WatchAlerts { .. } => {
                manager
                    .coordination
                    .authorize_action(manager, caller, users_alerts())
                    .await?;
                None
            }
            AlertMethod::SendAlert { to, .. } | AlertMethod::AlertInChat { to, .. } => {
                manager
                    .coordination
                    .scope_alert_target(manager, caller, to)
                    .await?;
                None
            }
            AlertMethod::ListAlerts {
                to: AlertsFor::Every,
                ..
            }
            | AlertMethod::MarkAlertsRead { .. }
            | AlertMethod::SendCopy { .. }
            | AlertMethod::WithdrawCopy { .. }
            | AlertMethod::ReturnCopy { .. }
            | AlertMethod::WithdrawAlert { .. } => None,
        })
    }

    fn need(&self) -> Need {
        match self {
            AlertMethod::ListAlerts { .. } => Need::ReadControlled(Reading::Only),
            AlertMethod::MarkAlertsRead { .. }
            | AlertMethod::ClearAlerts
            | AlertMethod::WatchAlerts { .. }
            | AlertMethod::SendAlert { .. }
            | AlertMethod::AlertInChat { .. }
            | AlertMethod::SendCopy { .. }
            | AlertMethod::WithdrawCopy { .. }
            | AlertMethod::ReturnCopy { .. }
            | AlertMethod::WithdrawAlert { .. } => Need::Control,
        }
    }
}

/// Long-lived stream of the user's alerts, this machine's and the other
/// joined machines': the unread backlog `after` has not passed, then each
/// new one as it comes, until the client hangs up.
async fn watch_alerts(
    mut stream: UnixStream,
    request_id: u64,
    manager: Arc<Manager>,
    keep_unread: bool,
    mut after: AlertCursor,
    recorded_on: Option<shoal_protocol::hub::Location>,
    startup: OperationGuard,
) -> Result<()> {
    let mut changed = manager.notifications.watch();
    protocol::write(&mut stream, &Response::new(request_id, Body::Ok)).await?;
    drop(startup);
    let (mut reader, mut writer) = stream.split();
    loop {
        let operation = manager.gates.operation().await;
        let batch = manager
            .notifications
            .after(&after, 100, recorded_on.as_ref())
            .await?;
        for alert in batch {
            after.deliver(&alert);
            let (marked, machine) = (MarkedAlert::of(&alert), alert.machine.clone());
            let response = Response::new(request_id, Body::Alert(alert));
            protocol::write(&mut writer, &response).await?;
            if keep_unread {
                continue;
            }
            // Marked where it is kept, since two machines' alerts may share
            // a number until the hub renumbers one.
            match machine {
                None => manager.notifications.mark_read(vec![marked]).await?,
                Some(machine) => {
                    let coordination = &manager.coordination;
                    let read = coordination.mark_copies_read(&*manager, &machine.id, vec![marked]);
                    read.await?
                }
            }
        }
        drop(operation);
        let mut closed = [0u8; 1];
        tokio::select! {
            recorded = changed.changed() => recorded?,
            // The client never writes; a read completes only when it hangs up.
            _ = tokio::io::AsyncReadExt::read(&mut reader, &mut closed) => return Ok(()),
        }
    }
}

#[cfg(test)]
mod tests;
