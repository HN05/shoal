use anyhow::{Context, Result, bail, ensure};
use shoal_forge_types::{
    backends::{ForgeKind, Routes as _},
    capability::{Support, Supports as _, Unsupported},
    items::{
        action::{Action, Edit},
        item::{Item, ItemState},
        reference::ItemRef,
    },
};
use shoal_protocol::links::pull_merge::QueueChange;
use shoal_refs::{BranchName, CommitId};

use crate::merge_queue::{CAPABILITIES, committed::QueueSettings};

/// What a merge, an automatic merge or its cancellation does in a queue
/// repository. The label carries no merge method, commit message or branch
/// deletion, so a merge that asks for one the queue would not apply is
/// refused.
pub(crate) fn queue_change(action: &Action, queue: &QueueSettings) -> Result<QueueChange> {
    let (Action::Merge {
        method,
        message,
        delete_branch,
        ..
    }
    | Action::AutoMerge {
        method,
        message,
        delete_branch,
        ..
    }) = action
    else {
        ensure!(
            matches!(action, Action::CancelAutoMerge),
            "only a merge goes through the merge queue"
        );
        return Ok(QueueChange::Unqueued);
    };
    let queued = queue.settings.method;
    if let Some(method) = method.filter(|method| *method != queued) {
        bail!(
            "-X {method}: this repository's merge queue merges every PR by {queued}, as [merge] method sets; leave out -X to queue the PR"
        );
    }
    ensure!(
        message.is_none(),
        "--message: the merge queue's label carries no commit message; leave out --message to queue the PR"
    );
    ensure!(
        !delete_branch,
        "--delete-branch: the merge queue deletes a PR's branch when the repository's merges do; leave out --delete-branch to queue the PR"
    );
    Ok(QueueChange::Queued)
}

/// A PR joins the queue only on a forge with every capability the queue
/// needs, so a label never waits for a queue that cannot run. Taking the
/// label off needs none of them.
pub(super) fn ensure_queue_runs(change: QueueChange, forge: ForgeKind) -> Result<()> {
    if change == QueueChange::Unqueued {
        return Ok(());
    }
    for &capability in CAPABILITIES {
        if let Support::Unsupported(hint) = forge.support(capability) {
            let unsupported = Unsupported {
                forge: forge.name(),
                capability,
                hint,
            };
            let refused = anyhow::Error::new(unsupported);
            let forge = forge.name();
            return Err(refused.context(format!(
                "the merge queue cannot run on {forge}: turn off [merge.queue] enabled in the default branch's .shoal.toml, or merge the PR on {forge}"
            )));
        }
    }
    Ok(())
}

/// The merge queue evicts a PR that is not open, is a draft or merges into
/// another branch than the default one, so such a PR is refused rather than
/// reported queued.
pub(super) fn ensure_queueable(
    pull: &ItemRef,
    item: &Item,
    default_branch: &BranchName,
) -> Result<()> {
    ensure!(
        item.state == ItemState::Open,
        "{pull} is {}: only an open PR joins the merge queue",
        item.state
    );
    let pr = item.pr.as_ref().context("the forge names no PR branches")?;
    ensure!(
        !pr.draft,
        "{pull} is a draft: mark it ready with shoal pr edit --no-draft, then queue it"
    );
    ensure!(
        pr.base == *default_branch,
        "{pull} merges into {}: the merge queue merges only into {default_branch}; merge it once {} has merged, or retarget it to {default_branch}",
        pr.base,
        pr.base
    );
    Ok(())
}

/// An approval binds the PR's head, which a label cannot hold the queue to.
pub(super) fn ensure_head(
    pull: &ItemRef,
    head: Option<&CommitId>,
    approved: &CommitId,
) -> Result<()> {
    let head = head.context("the forge names no PR head")?;
    ensure!(
        head == approved,
        "{pull} moved from {approved} to {head} since its merge was approved; run shoal merge again for the new head"
    );
    Ok(())
}

/// The queue's label on a PR, as the queue would read it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum QueueLabel {
    Absent,
    /// The queue ignores it: another login added it last, or the PR's head
    /// moved since, or the forge cannot tell which head it covered.
    Stale,
    /// The user's login added it last, at the PR's current head.
    Holding,
}

/// The label edits that leave the PR as `change` asks, none where it is so
/// already. Adding a label the PR carries records no new addition, so a stale
/// label comes off first and goes on again behind the queue.
pub(super) fn label_edits(
    change: QueueChange,
    label: QueueLabel,
    name: &str,
) -> Option<(Option<Action>, Action)> {
    let removal = || label_change(QueueChange::Unqueued, name);
    match (change, label) {
        (QueueChange::Queued, QueueLabel::Holding)
        | (QueueChange::Unqueued, QueueLabel::Absent) => None,
        (QueueChange::Queued, QueueLabel::Absent) => Some((None, label_change(change, name))),
        (QueueChange::Queued, QueueLabel::Stale) => {
            Some((Some(removal()), label_change(change, name)))
        }
        (QueueChange::Unqueued, _) => Some((None, removal())),
    }
}

pub(super) fn label_change(change: QueueChange, label: &str) -> Action {
    let label = vec![label.to_owned()];
    Action::edit(match change {
        QueueChange::Queued => Edit {
            add_labels: label,
            ..Edit::default()
        },
        QueueChange::Unqueued => Edit {
            remove_labels: label,
            ..Edit::default()
        },
    })
}

#[cfg(test)]
mod tests;
