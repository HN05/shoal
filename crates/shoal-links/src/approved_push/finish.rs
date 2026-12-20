use std::sync::Arc;

use shoal_daemon_base::alerts::{About, AlertKind};
use shoal_protocol::protocol::operations::{Ended, Failure};

use super::decide::{self, Ending};
use super::record::ApprovedPushRecord;
use crate::{Links, daemon::Daemon};

/// Tell the workspace how its push ended: the decision of its request, or
/// that the request waits to be approved again.
pub(super) async fn ended(
    links: &Arc<Links>,
    daemon: &dyn Daemon,
    record: &ApprovedPushRecord,
    ending: Ending,
) -> Ended {
    if let Ending::Decided(decided) = &ending {
        links.prune_proposal_files(daemon, &decided.request).await;
        let message = decided.message.clone();
        (daemon.alerts())
            .tell_space(&record.workspace, AlertKind::ApprovalDecided, message)
            .await;
    }
    let end = decide::end(ending);
    if let Ended::Failed(failure) = &end {
        tell_failed(links, daemon, record, failure).await;
    }
    end
}

async fn tell_failed(
    links: &Arc<Links>,
    daemon: &dyn Daemon,
    record: &ApprovedPushRecord,
    failure: &Failure,
) {
    let Ok(Some(request)) = links.approval_by_key(&record.approval).await else {
        return;
    };
    let reason = (failure.message()).map_or_else(|| failure.code().to_string(), Into::into);
    let message = format!(
        "approval {}: {}: {reason}; approve it again to retry",
        request.number.approval(),
        request.subject()
    );
    let about = About {
        name: request.space.clone(),
        id: Some(request.space_id.clone()),
        subject: None,
    };
    (daemon.alerts())
        .notify_about(about, AlertKind::PushFailed, message)
        .await;
}
