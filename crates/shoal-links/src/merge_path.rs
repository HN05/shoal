use anyhow::{Result, bail};
use shoal_forge::items::item::ItemRequests;
use shoal_forge_types::items::{item::ItemState, link::ItemKind, reference::ItemRef};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    model::{MergePath, Relation},
    space_names::SpaceSelector,
};
use shoal_store::State;

use crate::{Links, daemon::Daemon, forges, space::LinkSpace};

impl Links {
    pub async fn merge_path(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
    ) -> Result<MergePath> {
        let space = daemon.spaces().space(selector).await?;
        let workspace = space.worktree().is_some();
        let name = space.name.to_string();
        let open = match space.repository_id().is_some() {
            true => {
                let space = self.own_link_space(daemon, space).await?;
                self.open_own_pulls(space).await?
            }
            false => Vec::new(),
        };
        choose(workspace, &name, open)
    }

    async fn open_own_pulls(&self, space: LinkSpace) -> Result<Vec<ItemRef>> {
        let linked = own_pulls(&self.store.state(), &space.id)?;
        if linked.is_empty() {
            return Ok(linked);
        }
        let forge = forges::of_space(&self.forges, &space).await?;
        let account = self.forges.agent_account();
        let mut open = Vec::new();
        for pull in linked {
            pull.belongs_to(&forge)?;
            let current = forge
                .read(&account, ItemKind::Pr, pull.pull()?.get())
                .await?;
            if current.item.state == ItemState::Open {
                open.push(pull);
            }
        }
        Ok(open)
    }
}

fn own_pulls(state: &State, id: &SpaceId) -> Result<Vec<ItemRef>> {
    let mut pulls = crate::linked::assigned_items(state, id, Some(ItemKind::Pr))?;
    let opened = (crate::linked::recorded_items(state, id, Relation::Opened)?.into_iter())
        .filter(|item| item.kind() == ItemKind::Pr.into())
        .map(|item| item.url);
    for pull in opened {
        if !pulls.contains(&pull) {
            pulls.push(pull);
        }
    }
    Ok(pulls)
}

fn choose(workspace: bool, name: &str, open: Vec<ItemRef>) -> Result<MergePath> {
    match open.as_slice() {
        [pr] => Ok(MergePath::Pr { pr: pr.clone() }),
        [] if workspace => Ok(MergePath::Local),
        [] => bail!("chat {name} has no open PR to merge; pass a PR's number or URL"),
        several => {
            let urls: Vec<String> = several.iter().map(ToString::to_string).collect();
            bail!(
                "{name} has several open PRs: {}; pass the number or URL of the one to merge",
                urls.join(", ")
            )
        }
    }
}

#[cfg(test)]
mod tests;
