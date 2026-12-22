use std::sync::Arc;

use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::{
    Absent,
    alerts::{AlertKind, NewAlert},
    notifications::Notifications,
};
use shoal_ids::space_ids::SpaceId;

use crate::daemon::Messages;

pub(super) struct UserAlerts(pub(super) Arc<Notifications>);

/// Keeps the alerts it takes for spaces' agents.
pub(super) struct Agents(pub(super) super::Recorded);

impl Messages for Agents {
    fn message<'a>(
        &'a self,
        id: &'a SpaceId,
        kind: AlertKind,
        message: String,
    ) -> BoxFuture<'a, Result<()>> {
        Absent.message(id, kind, message)
    }

    fn alert<'a>(
        &'a self,
        id: &'a SpaceId,
        alert: NewAlert,
        for_user: bool,
    ) -> BoxFuture<'a, Result<bool>> {
        if id.is_root() {
            return Absent.alert(id, alert, for_user);
        }
        self.0.alerts.lock().unwrap().push((id.clone(), alert));
        Box::pin(async { Ok(true) })
    }
}

impl Messages for UserAlerts {
    fn message<'a>(
        &'a self,
        id: &'a SpaceId,
        kind: AlertKind,
        message: String,
    ) -> BoxFuture<'a, Result<()>> {
        Absent.message(id, kind, message)
    }

    fn alert<'a>(
        &'a self,
        id: &'a SpaceId,
        alert: NewAlert,
        for_user: bool,
    ) -> BoxFuture<'a, Result<bool>> {
        if !id.is_root() {
            return Absent.alert(id, alert, for_user);
        }
        Box::pin(async move {
            if for_user {
                self.0.record_for_user(alert).await?;
            }
            Ok(for_user)
        })
    }
}
