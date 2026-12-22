use anyhow::{Context, Result, ensure};
use shoal_daemon_base::callers::Caller;
use shoal_forge::{RepoRequests, items::item::ItemRequests};
use shoal_forge_types::{
    ForgeRepo,
    items::{
        action::Action,
        link::ItemKind,
        reference::{ItemInput, ItemRef},
    },
};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    links::pull_merge::{PullMerge, QueueChange},
    model::{ChangedOnBothSides, ConfirmedWarning, MergeWarning},
    protocol::RepoTarget,
};
use shoal_refs::CommitId;

use crate::{
    Links, actions::configure_merge, daemon::Daemon, place::Access, pull_merge::queue_change,
};

impl Links {
    pub async fn merge_warning(
        &self,
        daemon: &dyn Daemon,
        target: &RepoTarget,
        input: Option<ItemInput>,
    ) -> Result<Option<MergeWarning>> {
        let pull = self.context_pull(daemon, target, input, Access::Read, Caller::root());
        let (forge, url) = pull.await?;
        let number = url.pull()?;
        let recorded = self.recorded_for_pull(url.clone()).await?;
        if recorded.is_empty() {
            return Ok(None);
        }
        let account = self.forges.user_account();
        let current = forge.read(&account, ItemKind::Pr, number.get()).await?;
        let head = current.head_sha.context("the forge names no PR head")?;
        let base = current.item.pr.context("the forge names no PR base")?.base;
        let merged = Merged {
            head,
            target: base.into(),
        };
        let warning = warning(number.selector().to_string(), recorded, &merged);
        Ok(warning.map(|warning| MergeWarning {
            url: Some(url),
            ..warning
        }))
    }

    /// The PR is resolved once, so a link that changes while the warning is
    /// read leaves the merge with the PR it checked.
    pub async fn confirmed_merge(
        &self,
        daemon: &dyn Daemon,
        target: &RepoTarget,
        input: Option<ItemInput>,
        action: Action,
        confirmed: &ConfirmedWarning,
        caller: &Caller,
    ) -> Result<PullMerge> {
        ensure!(action.merges(), "only a merge confirms a merge warning");
        let pull = self.context_pull(daemon, target, input, Access::Read, Caller::root());
        let (_, url) = pull.await?;
        let current = (self.merge_warning(daemon, target, Some(url.clone().into()))).await?;
        ensure!(
            current == confirmed.warning,
            "the merge warning changed since you confirmed the merge; run shoal merge again"
        );
        let input = Some(url.into());
        (self.merge_pull(daemon, target, input, action, caller)).await
    }

    pub async fn bind_merge(
        &self,
        daemon: &dyn Daemon,
        target: &RepoTarget,
        input: Option<ItemInput>,
        action: &mut Action,
        caller: &Caller,
    ) -> Result<String> {
        let item = self.target_item(daemon, target, input, ItemKind::Pr, Access::Change, caller);
        let (target, url) = item.await?;
        let queue = self.merge_queue(daemon, &target).await?;
        let terms = match &queue {
            Some(queue) => {
                if queue_change(action, queue)? == QueueChange::Queued {
                    let head = self.queueable_head(&target, &url, queue).await?;
                    if action.merge_head().is_none() {
                        action.bind_merge_head(head);
                    }
                }
                " through the merge queue".to_owned()
            }
            None => {
                configure_merge(daemon, target.own_place(), action).await?;
                merge_terms(action)
            }
        };
        if action.merges() && action.merge_head().is_none() {
            let forge = target.into_forge()?;
            let pull = forge
                .pull_request(&self.forges.agent_account(), &url)
                .await?;
            let head = pull.head_commit.context("the forge names no PR head")?;
            action.bind_merge_head(head);
        }
        let at = (action.merge_head()).map_or_else(String::new, |head| format!(" at {head}"));
        Ok(format!("{} {url}{at}{terms}", action.name()))
    }

    pub async fn context_pull(
        &self,
        daemon: &dyn Daemon,
        target: &RepoTarget,
        input: Option<ItemInput>,
        access: Access,
        caller: &Caller,
    ) -> Result<(ForgeRepo, ItemRef)> {
        let item = self.target_item(daemon, target, input, ItemKind::Pr, access, caller);
        let (target, pull) = item.await?;
        Ok((target.into_forge()?, pull))
    }

    pub async fn recorded_for_pull(&self, url: ItemRef) -> Result<Vec<ChangedOnBothSides>> {
        let records = self.records.clone();
        (self.store)
            .read(move |read| {
                let mut found = Vec::new();
                for (id, record) in records.conflicts().changed_on_both_sides(read.state()) {
                    if links_pull(read.state(), &id, &url)? {
                        found.push(record);
                    }
                }
                Ok(found)
            })
            .await
    }
}

/// The merge method and the whole squash message an approval binds, so
/// another body needs another decision.
fn merge_terms(action: &Action) -> String {
    let (Action::Merge {
        method, message, ..
    }
    | Action::AutoMerge {
        method, message, ..
    }) = action
    else {
        return String::new();
    };
    let mut terms = method.map_or_else(String::new, |method| format!(" by {method}"));
    if let Some(message) = message {
        terms.push_str(&format!(" as {:?}", message.trim()));
    }
    terms
}

fn links_pull(state: &shoal_store::State, id: &SpaceId, url: &ItemRef) -> Result<bool> {
    let links = crate::linked::assigned_items(state, id, Some(ItemKind::Pr))?;
    Ok(links.contains(url))
}

pub struct Merged {
    pub head: CommitId,
    pub target: String,
}

pub fn warning(
    subject: String,
    recorded: Vec<ChangedOnBothSides>,
    merged: &Merged,
) -> Option<MergeWarning> {
    let recorded = recorded
        .into_iter()
        .find(|recorded| recorded.head == merged.head && recorded.target == merged.target)?;
    Some(MergeWarning {
        subject,
        target: recorded.target,
        files: recorded.files,
        url: None,
    })
}
