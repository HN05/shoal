use shoal_ids::space_ids::SpaceId;
use shoal_protocol::protocol::operations::{Ended, Failure, Outcome};

use super::decide::{self, Ending};
use super::record::UnmergeRecord;
use crate::notifications::{About, AlertKind};
use crate::{Spaces, daemon::Daemon, log};

impl Spaces {
    /// How the operation of the unmerge of `record` in `workspace` ends
    /// once it ended with `ending`. The space that began an unmerge a
    /// restart cut off hears of its end, since no caller follows it.
    pub(super) async fn end_unmerge(
        &self,
        daemon: &dyn Daemon,
        workspace: SpaceId,
        record: &UnmergeRecord,
        ending: Ending,
    ) -> Ended {
        let ended = ended(workspace, record, ending);
        if record.resumed {
            tell_resumed_end(daemon, record, &ended).await;
        }
        ended
    }
}

fn ended(workspace: SpaceId, record: &UnmergeRecord, ending: Ending) -> Ended {
    let message = match ending {
        Ending::Unmerged => match decide::unmerged(workspace, record) {
            Ok(unmerged) => return Ended::Succeeded(Box::new(Outcome::Unmerged(unmerged))),
            Err(error) => format!("{error:#}"),
        },
        Ending::Failed { message } => message,
        Ending::Cancelled => decide::cancellation(record),
    };
    Ended::Failed(Failure::Failed { message })
}

async fn tell_resumed_end(daemon: &dyn Daemon, record: &UnmergeRecord, ended: &Ended) {
    let (branch, default) = (&record.planned.branch, &record.planned.default_branch);
    let message = match ended {
        Ended::Succeeded(_) => format!(
            "The unmerge of {branch}, which the daemon resumed after a restart, took it out of {default}"
        ),
        Ended::Failed(failure) => format!(
            "The unmerge of {branch}, which the daemon resumed after a restart, failed: {}",
            failure.message().unwrap_or("it did not finish")
        ),
    };
    let (scope, kind) = (&record.scope, AlertKind::UnmergeEnded);
    if !scope.is_root() {
        let queued = daemon
            .messages()
            .queue_agent_message(scope, kind, message.clone());
        match queued.await {
            Ok(()) => return,
            Err(error) => log!("the end of the unmerge of {branch} not told to {scope}: {error:#}"),
        }
    }
    let about = About {
        id: (!scope.is_root()).then(|| scope.clone()),
        ..About::default()
    };
    let coordination = daemon.coordination();
    let recorded =
        coordination.record_notification(daemon.coordination_daemon(), about, kind, message);
    if let Err(error) = recorded.await {
        log!("the end of the unmerge of {branch} not reported: {error:#}");
    }
}
