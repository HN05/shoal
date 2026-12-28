use std::sync::Arc;

use anyhow::Result;
use futures_util::future::BoxFuture;

use super::{Coordinators, Notifications, Source, owner_and, tell_machine_in};
use crate::alerts::{NewAlert, Sent};

/// The [`Coordinators`] of a machine without agents, so the user hears all.
pub struct UserAlone(pub Arc<Notifications>);

impl Coordinators for UserAlone {
    fn tell<'a>(
        &'a self,
        alert: NewAlert,
        for_user: bool,
        _: Source,
    ) -> BoxFuture<'a, Result<Sent>> {
        Box::pin(async move {
            if !for_user {
                return Ok(Sent::default());
            }
            let id = self.0.record_for_user(alert).await?;
            Ok(Sent {
                alerts: vec![id],
                user: true,
                ..Sent::default()
            })
        })
    }

    fn tell_machine(&self, alert: NewAlert) -> BoxFuture<'_, Result<Sent>> {
        Box::pin(async move {
            let telling = (self.0.store).write(move |tx| {
                let told = tell_machine_in(tx, &alert, &owner_and(&[]), |agent| {
                    unreachable!("{agent} runs no agent")
                })?;
                Ok(told.0)
            });
            let sent = telling.await?;
            self.0.recorded();
            Ok(sent)
        })
    }
}
