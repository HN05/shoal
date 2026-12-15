use std::path::PathBuf;

use shoal_daemon_base::{alerts::About, log};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{alerts::AlertKind, links::revert::RevertEnd};
use shoal_selectors::Selector;

use super::{
    decide::{self, Ending},
    record::RevertRecord,
};
use crate::daemon::Daemon;

pub(super) async fn ended(daemon: &dyn Daemon, record: &RevertRecord, ending: Ending) -> RevertEnd {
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
