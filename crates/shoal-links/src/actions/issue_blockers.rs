//! Which issue a change of blockers edits, and which items it names.
use anyhow::Result;
use shoal_daemon_base::{blockers::IssueBlockerEdit, callers::Caller};
use shoal_forge::{items::item::ItemRequests, transport::account::Account};
use shoal_forge_types::{
    ForgeRepo,
    items::{
        dependency::BlockerChanges,
        link::ItemKind,
        reference::{ItemInput, ItemRef},
    },
};
use shoal_protocol::protocol::RepoTarget;

use crate::{
    Links,
    daemon::Daemon,
    place::{Access, Place},
};

impl Links {
    /// The issue `input` names in the `target` repository, or the space's
    /// linked issue, with the items `changes` names there and the account
    /// that edits the issue, as an edit of it does.
    pub async fn issue_blocker_edit(
        &self,
        daemon: &dyn Daemon,
        target: &RepoTarget,
        input: Option<ItemInput>,
        changes: &BlockerChanges,
        caller: &Caller,
    ) -> Result<IssueBlockerEdit> {
        let targeted = self.target_item(
            daemon,
            target,
            input,
            ItemKind::Issue,
            Access::Change,
            caller,
        );
        let (target, issue) = targeted.await?;
        let account = self.target_account(&target, Access::Change, caller);
        let space = target.own_place().and_then(Place::space_id).cloned();
        let forge = target.forge()?;
        Ok(IssueBlockerEdit {
            add: named_items(forge, &account, &changes.add).await?,
            remove: named_items(forge, &account, &changes.remove).await?,
            space,
            issue,
            account,
        })
    }
}

/// The items `inputs` name, a number by the kind the forge gives it in
/// `forge`.
pub(crate) async fn named_items(
    forge: &ForgeRepo,
    account: &Account,
    inputs: &[ItemInput],
) -> Result<Vec<ItemRef>> {
    let mut items = Vec::new();
    for input in inputs {
        items.push(match input {
            ItemInput::Url(item) => item.clone(),
            ItemInput::Number(number) => {
                let kind = forge.item_kind(account, *number).await?;
                ItemRef::numbered(forge, kind.into(), *number)?
            }
        });
    }
    Ok(items)
}
