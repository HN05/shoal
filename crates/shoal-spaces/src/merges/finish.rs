use shoal_daemon_base::alerts::About;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::alerts::AlertKind;
use shoal_protocol::protocol::operations::Ended;
use shoal_selectors::Selector;

use super::decide::{self, Ending};
use super::record::MergeRecord;
use crate::{Spaces, daemon::Daemon};

impl Spaces {
    /// How the operation of the merge of `workspace` ends with `ending`, as
    /// `record` left it. A pushed merge's CI runs are followed, and the end
    /// of a merge a restarted daemon resumed is told to the space that
    /// asked for it, which follows no operation.
    pub(super) async fn end_merge(
        &self,
        daemon: &dyn Daemon,
        workspace: &SpaceId,
        record: &MergeRecord,
        ending: Ending,
    ) -> Ended {
        let found = self.workspace_by_id(workspace).await.ok();
        if let (Ending::Merged(merged), Some(push), Some(found)) = (&ending, record.push(), &found)
            && merged.pushed_to.is_some()
        {
            let pushed = (workspace, found.path.as_path());
            (self.follow_pushed_merge_runs(daemon, pushed, push, merged)).await;
        }
        let ended = decide::end(ending);
        if record.resumed {
            let named = found.map_or_else(
                || workspace.to_string(),
                |found| Selector::from(found.number).to_string(),
            );
            tell_caller(daemon, record, resumed_end(&named, &ended)).await;
        }
        ended
    }
}

fn resumed_end(workspace: &str, ended: &Ended) -> String {
    let resumed = "which the daemon resumed after a restart";
    match ended {
        Ended::Succeeded(_) => format!("The merge of workspace {workspace}, {resumed}, merged"),
        Ended::Failed(failure) => {
            let reason = (failure.message().map(str::to_owned))
                .unwrap_or_else(|| failure.code().to_string());
            format!("The merge of workspace {workspace}, {resumed}, failed: {reason}")
        }
    }
}

/// Tell the space that asked for the merge, else the user.
async fn tell_caller(daemon: &dyn Daemon, record: &MergeRecord, message: String) {
    let (coordination, kind) = (daemon.coordination(), AlertKind::MergeEnded);
    let scope = record.scope_space_id.as_ref();
    if let Some(scope) = scope
        && (coordination.tell_space(daemon.coordination_daemon(), scope, kind, message.clone()))
            .await
    {
        return;
    }
    let about = About {
        id: scope.cloned(),
        ..About::default()
    };
    (coordination.notify_about(daemon.coordination_daemon(), about, kind, message)).await;
}
