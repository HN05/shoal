use std::{path::PathBuf, sync::Arc};

use anyhow::Result;
use shoal_daemon_base::alerts::About;
use shoal_daemon_base::log;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::alerts::AlertKind;
use shoal_protocol::links::revert::{RevertAction, RevertEnd, RevertEvent};
use shoal_selectors::Selector;
use shoal_store::operations::OperationId;

use super::decide::{self, Ending, Event};
use super::operation::{self, Stepped};
use super::record::RevertRecord;
use crate::{Links, daemon::Daemon};

impl Links {
    /// Record what `event`, from the worker operation `worker`, says of the
    /// revert `id`'s last step, and return the step it takes next.
    pub async fn step_revert(
        self: &Arc<Self>,
        daemon: &dyn Daemon,
        id: OperationId,
        worker: String,
        event: RevertEvent,
    ) -> Result<RevertAction> {
        let stepped = (self.store)
            .write(move |tx| operation::step(tx, id, &worker, &Event::Worker(&event)))
            .await?;
        Ok(self.followed(daemon, stepped).await)
    }

    /// Cancel the revert the worker operation `worker` carries out, which
    /// undoes it until its PR starts to open; `None` when no revert has that
    /// worker. Whether the worker's step is interrupted otherwise.
    pub async fn cancel_revert(&self, daemon: &dyn Daemon, worker: &str) -> Result<Option<bool>> {
        let worker = worker.to_owned();
        let cancelled = (self.store)
            .write(move |tx| {
                let Some(revert) = operation::of_worker(&tx.state(), &worker)? else {
                    return Ok(None);
                };
                operation::change(tx, &revert, &Event::Cancel).map(Some)
            })
            .await?;
        let Some((decision, stepped)) = cancelled else {
            return Ok(None);
        };
        self.followed(daemon, stepped).await;
        Ok(Some(decision.interrupt))
    }

    /// The step a decision left its worker to take, once what an ended
    /// revert leaves behind is settled.
    pub(super) async fn followed(&self, daemon: &dyn Daemon, stepped: Stepped) -> RevertAction {
        match stepped {
            Stepped::Next(action) => action,
            Stepped::Ended { record, ending } => {
                RevertAction::End(self.ended(daemon, &record, ending).await)
            }
        }
    }

    /// How the revert of `record` ended, once its copies of attached files
    /// are gone and, where no caller follows it, its caller has heard.
    async fn ended(&self, daemon: &dyn Daemon, record: &RevertRecord, ending: Ending) -> RevertEnd {
        let number = match &record.workspace {
            Some(id) => workspace_number(daemon, id).await,
            None => None,
        };
        let end = decide::end(ending, record, number);
        if let Some(files) = record.files.clone() {
            remove_files(files).await;
        }
        if record.resumed {
            tell_caller(daemon, record, resumed_end(record, &end, number)).await;
        }
        end
    }

    /// Forget the revert `id`, whose worker never started.
    pub(super) async fn forget_revert(&self, id: OperationId) {
        let forgotten = (self.store)
            .write(move |tx| {
                crate::operations::LinkOperations::finish(tx, id);
                Ok(())
            })
            .await;
        if let Err(error) = forgotten {
            log!("revert {id} not forgotten: {error:#}");
        }
    }
}

/// Remove `files`, a revert's copies of the files its PR attaches.
pub(super) async fn remove_files(files: PathBuf) {
    let removed = tokio::task::spawn_blocking(move || std::fs::remove_dir_all(files));
    if let Ok(Err(error)) = removed.await {
        log!("a revert's copies of attached files not removed: {error}");
    }
}

async fn workspace_number(daemon: &dyn Daemon, id: &SpaceId) -> Option<Selector> {
    let space = daemon.spaces().find_space(id).await.ok().flatten()?;
    Some(Selector::from(space.number))
}

/// What the caller of a revert a restarted daemon resumed hears of its
/// end.
fn resumed_end(record: &RevertRecord, end: &RevertEnd, number: Option<Selector>) -> String {
    let pr = &record.pr;
    match end {
        RevertEnd::Opened { warning, .. } => {
            let opened = record.opened.as_deref().unwrap_or("its PR");
            let from =
                number.map_or_else(String::new, |number| format!(" from workspace {number}"));
            let warning = warning
                .as_ref()
                .map_or_else(String::new, |w| format!("; {w}"));
            format!(
                "The revert of {pr}, which the daemon resumed after a restart, opened {opened}{from}{warning}"
            )
        }
        RevertEnd::Failed { message } => {
            format!(
                "The revert of {pr}, which the daemon resumed after a restart, failed: {message}"
            )
        }
    }
}

/// Tell the agent of the space that asked for the revert, or else its
/// coordinator or the user.
async fn tell_caller(daemon: &dyn Daemon, record: &RevertRecord, message: String) {
    let scope = &record.scope;
    let kind = AlertKind::RevertEnded;
    if *scope != SpaceId::root()
        && daemon
            .alerts()
            .tell_space(scope, kind, message.clone())
            .await
    {
        return;
    }
    let about = About {
        id: (*scope != SpaceId::root()).then(|| scope.clone()),
        ..About::default()
    };
    daemon.alerts().notify_about(about, kind, message).await;
}
