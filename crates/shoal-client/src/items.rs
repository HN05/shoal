use crate::clock::Instant;
use anyhow::Result;

use crate::{
    connection::{Daemon, Prepared, Sendable as _, await_reply, request},
    forge::items::{
        action::Action,
        create::{NewIssue, PullOptions},
        dependency::{BlockerChanges, IssueBlockers},
        item::Item,
        link::{ItemKind, LinkKind, Selection},
        reference::ItemInput,
        sub_issue::{SubIssueChanges, SubIssueList},
    },
};
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::space_names::SpaceSelector;
use shoal_protocol::{
    links::{
        OpenOutcome, Updates,
        issue::Claim,
        label::{DeletionStep, LabelChange, LabelDeletion, LabelOutcome},
    },
    model::Relation,
    protocol::{Body, ItemMethod, RepoTarget},
};

/// Link the `kind` item `item` names to `space` as `relation`, with the
/// title lists show when the caller knows it; an issue it assigns while
/// other spaces work it is refused unless `claim` shares it.
pub fn link(
    space: SpaceSelector,
    (relation, kind): (Relation, LinkKind),
    item: ItemInput,
    title: Option<String>,
    claim: Claim,
) -> Prepared<shoal_protocol::links::Linked> {
    Prepared::new(ItemMethod::LinkItem {
        space,
        kind,
        item,
        relation,
        title,
        claim,
    })
}

/// Link the issues, opened and related items `links` carries to `space`,
/// as a moved space brings them; the caller links its PRs.
pub async fn relink(
    daemon: &impl Daemon,
    space: SpaceSelector,
    links: shoal_protocol::model::SpaceLinks,
) -> Result<shoal_protocol::links::Linked> {
    request(daemon, ItemMethod::RelinkSpace { space, links }).await
}

pub fn unlink(
    space: SpaceSelector,
    relation: Relation,
    kind: Option<LinkKind>,
    item: Option<ItemInput>,
) -> Prepared<shoal_protocol::links::Unlinked> {
    Prepared::new(ItemMethod::UnlinkItems {
        space,
        relation,
        kind,
        item,
    })
}

pub fn watch(
    space: SpaceSelector,
    selection: Selection,
    repository: Option<RepositoryId>,
    timeout_secs: Option<u64>,
) -> Prepared<Updates> {
    Prepared::new(ItemMethod::WatchItems {
        space,
        selection,
        repository,
        timeout_secs,
    })
}

/// The next activity on the items of `space` that `selection` selects,
/// waiting across daemon restarts until `deadline`. A chat without a
/// repository selects an item of the registered `repository`. `restarted`
/// says the daemon restarted before the wait began. Waiting acknowledges
/// nothing.
pub async fn await_updates(
    daemon: &impl Daemon,
    space: &SpaceSelector,
    selection: Selection,
    repository: Option<RepositoryId>,
    deadline: Option<Instant>,
    restarted: bool,
) -> Result<Updates> {
    let method = || {
        let timeout = seconds_left(deadline);
        watch(
            space.clone(),
            selection.clone(),
            repository.clone(),
            timeout,
        )
        .into_operation()
    };
    let reply = await_reply(daemon, method, restarted);
    let body = match deadline {
        None => reply.await?,
        Some(deadline) => match crate::clock::timeout_at(deadline, reply).await {
            Ok(reply) => reply?,
            Err(_) => Body::PrUpdates(Updates {
                updates: Vec::new(),
                alerts: Vec::new(),
                leftovers: Vec::new(),
                own_memory_rise: None,
                timed_out: true,
                superseded: false,
            }),
        },
    };
    Updates::try_from(body)
}

/// The whole seconds before `deadline`, at least one.
pub fn seconds_left(deadline: Option<Instant>) -> Option<u64> {
    let left = deadline?.saturating_duration_since(Instant::now());
    Some((left.as_secs() + u64::from(left.subsec_nanos() > 0)).max(1))
}

pub async fn check_open_pull(
    daemon: &impl Daemon,
    workspace: SpaceSelector,
    labels: Vec<String>,
) -> Result<bool> {
    let push: shoal_protocol::links::BranchPush =
        request(daemon, ItemMethod::CheckOpenPull { workspace, labels }).await?;
    Ok(push.held)
}

/// Open the PR of `workspace`'s branch with `options`; `push_held` says
/// the `push` permission held the branch's push back for approval, and
/// `opening` names the PR opening that this carries out.
pub fn open_pull(
    workspace: SpaceSelector,
    options: PullOptions,
    push_held: bool,
    opening: Option<i64>,
) -> Prepared<OpenOutcome> {
    Prepared::new(ItemMethod::OpenPull {
        workspace,
        options,
        push_held,
        opening,
    })
}

pub fn open_issue(
    target: RepoTarget,
    issue: NewIssue,
    link: bool,
    blockers: Vec<ItemInput>,
) -> Prepared<OpenOutcome> {
    Prepared::new(ItemMethod::OpenIssue {
        target,
        issue,
        link,
        blockers,
    })
}

/// Create or edit a label of the `target` repository, or propose the
/// change where the caller's `labels` permission asks approval.
pub fn change_label(target: RepoTarget, change: LabelChange) -> Prepared<LabelOutcome> {
    Prepared::new(ItemMethod::ChangeLabel { target, change })
}

/// Take the deletion `step` of a label of the `target` repository: plan it
/// for the caller to confirm, or delete the label as the confirmed plan read
/// it. Where the caller's `labels` permission asks approval, the daemon
/// proposes the deletion instead.
pub fn delete_label(target: RepoTarget, step: DeletionStep) -> Prepared<LabelDeletion> {
    Prepared::new(ItemMethod::DeleteLabel { target, step })
}

/// Add and remove the blockers `changes` names of the issue `item` names in
/// the `target` repository, or of the space's linked issue.
pub fn edit_issue_blockers(
    target: RepoTarget,
    item: Option<ItemInput>,
    changes: BlockerChanges,
) -> Prepared<IssueBlockers> {
    Prepared::new(ItemMethod::EditIssueBlockers {
        target,
        item,
        changes,
    })
}

/// Add and remove the sub-issues `changes` names of the issue `item` names
/// in the `target` repository, or of the space's linked issue.
pub fn edit_sub_issues(
    target: RepoTarget,
    item: Option<ItemInput>,
    changes: SubIssueChanges,
) -> Prepared<SubIssueList> {
    Prepared::new(ItemMethod::EditSubIssues {
        target,
        item,
        changes,
    })
}

pub fn revert_pull(
    space: SpaceSelector,
    item: Option<ItemInput>,
    options: PullOptions,
) -> Prepared<OpenOutcome> {
    Prepared::new(ItemMethod::RevertPull {
        space,
        item,
        options,
    })
}

pub fn act(
    target: RepoTarget,
    kind: ItemKind,
    item: Option<ItemInput>,
    action: Action,
) -> Prepared<Item> {
    Prepared::new(ItemMethod::ItemAction {
        target,
        kind,
        item,
        action,
        confirmed: None,
    })
}

/// Carry out `action`, a merge, an automatic merge or its cancellation of
/// the PR `item` names or of the linked one. The daemon refuses a merge
/// unless it still has the warning `confirmed` names; without it, the merge
/// goes ahead whatever it warns about.
pub async fn merge(
    daemon: &impl Daemon,
    target: RepoTarget,
    item: Option<ItemInput>,
    action: Action,
    confirmed: Option<shoal_protocol::model::ConfirmedWarning>,
) -> Result<shoal_protocol::links::pull_merge::PullMerge> {
    let method = ItemMethod::ItemAction {
        target,
        kind: ItemKind::Pr,
        item,
        action,
        confirmed,
    };
    request(daemon, method).await
}

#[cfg(test)]
mod tests;
