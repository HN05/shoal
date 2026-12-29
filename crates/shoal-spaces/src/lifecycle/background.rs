use crate::Spaces;
use crate::daemon::Daemon;
use std::sync::Arc;

use anyhow::{Context as _, Result};
use tokio::sync::oneshot;

use super::Removal;
use crate::{
    model::Space,
    removal::{InspectionPolicy, UnsavedWork},
    removing::Reservation,
    {
        alerts::NewAlert,
        log,
        notifications::{About, AlertKind},
        scope::Caller,
        time::UnixTime,
    },
};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_names::SpaceSelector;

impl Spaces {
    /// The rest goes on in the background, which a daemon update waits for. A
    /// failure from then on retains the space and reaches the agent of the
    /// caller's space, or else the user.
    pub async fn start_removal(
        &self,
        daemon: &Arc<dyn Daemon>,
        selector: &SpaceSelector,
        unsaved: UnsavedWork,
        caller: &Caller,
    ) -> Result<Space> {
        let id = self.select_space_id(selector).await?;
        let reserved = self.reserve_removal(&id, manual(&unsaved))?;
        (self.start_reserved_removal(daemon, reserved, unsaved, caller)).await
    }

    /// [`Self::start_removal`] of a space the caller reserved, which nothing
    /// else could remove since.
    pub(crate) async fn start_reserved_removal(
        &self,
        daemon: &Arc<dyn Daemon>,
        reserved: Reservation,
        unsaved: UnsavedWork,
        caller: &Caller,
    ) -> Result<Space> {
        let operation = self.gates.owned_operation().await;
        let id = reserved.space().clone();
        let (checked, passed) = oneshot::channel();
        let daemon = daemon.clone();
        let requester = caller.space_id.clone().unless_root();
        // The reservation lives in the task, which reports the first checks'
        // outcome and goes on after them.
        tokio::spawn(async move {
            let _operation = operation;
            let removal = manual(&unsaved);
            let mut checked = Some(checked);
            let mut started = None;
            let removed =
                daemon
                    .spaces()
                    .remove_reserved_checked(&*daemon, reserved, removal, |space| {
                        if let Some(checked) = checked.take() {
                            let _ = checked.send(Ok(space.clone()));
                        }
                        started = Some(space.clone());
                        Ok(())
                    });
            let Err(error) = removed.await else {
                return;
            };
            match (checked, started) {
                (Some(checked), _) => {
                    let _ = checked.send(Err(error));
                }
                (None, Some(space)) => {
                    daemon
                        .spaces()
                        .report_failed_removal(&*daemon, &space, requester.as_ref(), &error)
                        .await;
                }
                (None, None) => log!("removal of {id} failed: {error:#}"),
            }
        });
        passed
            .await
            .context("the removal ended before its checks")?
    }

    /// A requesting space removed before it reads the message hands it to the
    /// user.
    async fn report_failed_removal(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
        requester: Option<&SpaceId>,
        error: &anyhow::Error,
    ) {
        let kind = AlertKind::RemovalFailed;
        let next = match self.removal_retry_at(&space.id).await {
            Some(at) if at > UnixTime::now() => {
                format!("Shoal tries again at {}", at.local_minutes())
            }
            Some(_) => "Shoal tries again shortly".to_owned(),
            None => "removing it again tries again".to_owned(),
        };
        let message = format!("removal failed: {error:#}; the space stays, and {next}");
        if let Some(requester) = requester {
            let about = About::space(&space.name, &space.id);
            let alert = NewAlert::shoal(kind, about, message.clone());
            let queued = daemon.messages().queue_alert(requester, alert, true);
            match queued.await {
                Ok(_) => return,
                Err(error) => log!("removal failure not sent to {requester}: {error:#}"),
            }
        }
        daemon
            .coordination()
            .notify_about(
                daemon.coordination_daemon(),
                About::space(&space.name, &space.id),
                kind,
                message,
            )
            .await;
    }
}

fn manual(unsaved: &UnsavedWork) -> Removal<'_> {
    Removal::Manual {
        unsaved,
        inspection: InspectionPolicy::GitOnly,
        taking: None,
        for_repository: None,
        moved: None,
        lives_on: false,
    }
}

#[cfg(test)]
mod tests;
