//! A machine whose only party is space 0, the user, whose alerts a hub's
//! notifications keep.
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

/// Space 0 takes what is for the user into these notifications; no space
/// has an agent to queue for.
pub(super) struct UserAlerts(pub(super) Arc<Notifications>);

impl Messages for UserAlerts {
    fn message<'a>(
        &'a self,
        id: &'a SpaceId,
        kind: AlertKind,
        message: String,
    ) -> BoxFuture<'a, Result<()>> {
        Absent.message(id, kind, message)
    }

    fn message_next_turn<'a>(
        &'a self,
        id: &'a SpaceId,
        kind: AlertKind,
        message: String,
    ) -> BoxFuture<'a, Result<()>> {
        Absent.message_next_turn(id, kind, message)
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
