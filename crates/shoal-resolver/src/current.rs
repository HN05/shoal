use std::path::Path;

use anyhow::Result;
use shoal_daemon_base::callers::{Caller, Requester as _};
use shoal_forge_types::items::link::LinkKind;
use shoal_forge_types::items::reference::ItemRef;
use shoal_ids::repository_ids::RepositoryNumber;
use shoal_ids::space_ids::SpaceNumber;
use shoal_protocol::entities::{Entity, Resolved};
use shoal_protocol::model::Relation;
use shoal_protocol::refusal::{Reason, Refusal};
use shoal_selectors::{Current, RepositoryItem, Selector};

use crate::daemon::{Daemon, FoundRepository, SpaceFacts};
use crate::resolution::Context;

/// The entity `current` names for `caller`, whose working directory is
/// `directory`, with its selector as the caller reads it. The current space
/// is the caller's own, or for a caller that finds it by its directory, the
/// workspace of this machine whose worktree holds the directory.
pub async fn resolve_current(
    daemon: &dyn Daemon,
    caller: &Caller,
    directory: Option<&Path>,
    current: Current,
) -> Result<Resolved> {
    let space = current_space(daemon, caller, directory).await?;
    let context = Context::of(daemon, space.as_ref().map(|space| &space.id)).await?;
    let here = Here {
        daemon,
        caller,
        directory,
        space,
    };
    let (entity, whole) = match current {
        Current::Innermost => here.innermost().await?,
        Current::Space => self::space(here.space(current)?),
        Current::Parent => here.parent().await?,
        Current::Repository => match here.repository().await? {
            Some(found) => repository(found),
            None => return Err(none(current, "no space or registered checkout holds it")),
        },
        Current::Machine => here.machine().await?,
        Current::Pr => here.pr().await?,
    };
    Ok(Resolved {
        selector: context.reader.read(whole),
        entity,
    })
}

/// The caller's current space, with what a set reads of it; none for the
/// user outside every workspace.
async fn current_space(
    daemon: &dyn Daemon,
    caller: &Caller,
    directory: Option<&Path>,
) -> Result<Option<SpaceFacts>> {
    let id = match caller.finds_current_space_by_directory() {
        false => Some(caller.space_id.clone()),
        true => match directory {
            Some(directory) => {
                (daemon.spaces().at_directory(directory).await?).map(|found| found.id)
            }
            None => None,
        },
    };
    match id {
        Some(id) => daemon.spaces().facts(&id).await,
        None => Ok(None),
    }
}

/// Where the caller is: its directory and its current space.
struct Here<'a> {
    daemon: &'a dyn Daemon,
    caller: &'a Caller,
    directory: Option<&'a Path>,
    space: Option<SpaceFacts>,
}

impl Here<'_> {
    /// The space, else the repository of the registered checkout the
    /// directory is in, else this machine.
    async fn innermost(&self) -> Result<(Entity, Selector)> {
        if let Some(space) = &self.space {
            return Ok(self::space(space));
        }
        match self.checkout().await? {
            Some(found) => Ok(repository(found)),
            None => self.machine().await,
        }
    }

    fn space(&self, current: Current) -> Result<&SpaceFacts> {
        (self.space.as_ref()).ok_or_else(|| none(current, "no workspace's worktree holds it"))
    }

    async fn parent(&self) -> Result<(Entity, Selector)> {
        let space = self.space(Current::Parent)?;
        let Some(parent) = &space.parent else {
            let message = format!(
                "{} is top-level, below no space",
                Selector::Space(space.number)
            );
            return Err(Refusal::new(Reason::NotFound, message).into());
        };
        let found = self.daemon.spaces().space(parent).await?;
        let found = found.ok_or_else(|| none(Current::Parent, "its parent is gone"))?;
        let message = format!(
            "{}'s parent is not a space you read",
            Selector::Space(space.number)
        );
        (self.daemon.reach())
            .ensure_reads(self.caller, &found.id, message)
            .await?;
        let (id, name) = (found.id, found.name);
        Ok((Entity::Space { id, name }, Selector::Space(found.number)))
    }

    /// The current space's repository, else that of the registered
    /// checkout the directory is in.
    async fn repository(&self) -> Result<Option<FoundRepository>> {
        let Some(space) = &self.space else {
            return self.checkout().await;
        };
        match space.repository {
            Some(number) => self.daemon.repositories().numbered(number).await,
            None => Ok(None),
        }
    }

    async fn checkout(&self) -> Result<Option<FoundRepository>> {
        match self.directory {
            Some(directory) => self.daemon.repositories().at_directory(directory).await,
            None => Ok(None),
        }
    }

    async fn machine(&self) -> Result<(Entity, Selector)> {
        let no_hub = || {
            none(
                Current::Machine,
                "this machine is in no hub, which numbers machines",
            )
        };
        let id = self.daemon.machines().here().await?.ok_or_else(no_hub)?;
        let machines = self.daemon.machines().machines().await?;
        let found = (machines.into_iter()).find(|machine| machine.id == id);
        let found = found.ok_or_else(no_hub)?;
        let (id, name) = (found.id, found.name);
        Ok((
            Entity::Machine { id, name },
            Selector::Machine(found.number),
        ))
    }

    /// The one PR of its own repository the current space links as
    /// assigned or opened.
    async fn pr(&self) -> Result<(Entity, Selector)> {
        let space = self.space(Current::Pr)?;
        let repository = match self.repository().await? {
            Some(found) => found,
            None => return Err(none(Current::Pr, "the current space has no repository")),
        };
        let own = self.own_prs(space, &repository).await?;
        the_pr(space.number, repository.number, own)
    }

    /// The PRs `space` links as assigned or opened that are of
    /// `repository`, as its forge names them.
    async fn own_prs(
        &self,
        space: &SpaceFacts,
        repository: &FoundRepository,
    ) -> Result<Vec<ItemRef>> {
        let mut own = Vec::new();
        for url in linked_prs(space) {
            let number = url.number().get();
            let item = (self.daemon.repositories())
                .item(&repository.id, LinkKind::Pr, number)
                .await?;
            if item == *url {
                own.push(url.clone());
            }
        }
        Ok(own)
    }
}

/// The PR `pr.` names among `own`, the PRs of the repository numbered
/// `repository` that the space numbered `space` links: its only one,
/// refused when it links none or several.
fn the_pr(
    space: SpaceNumber,
    repository: RepositoryNumber,
    own: Vec<ItemRef>,
) -> Result<(Entity, Selector)> {
    let space = Selector::Space(space);
    match <[ItemRef; 1]>::try_from(own) {
        Ok([only]) => {
            let item = RepositoryItem {
                repository: Some(repository),
                number: only.number().get(),
            };
            Ok((Entity::Item { url: only }, Selector::Pr(item)))
        }
        Err(own) if own.is_empty() => Err(none(Current::Pr, &format!("{space} links no PR"))),
        Err(several) => {
            let listed: Vec<_> = (several.iter())
                .map(|url| url.selector().to_string())
                .collect();
            let message = format!(
                "`pr.` is ambiguous: {space} links {}; name one",
                listed.join(", ")
            );
            Err(Refusal::new(Reason::NotFound, message).into())
        }
    }
}

/// The PRs `space` links as its own work or opened.
fn linked_prs(space: &SpaceFacts) -> impl Iterator<Item = &ItemRef> {
    (space.links.iter())
        .filter(|(relation, _)| matches!(relation, Relation::Assigned | Relation::Opened))
        .map(|(_, url)| url)
        .filter(|url| url.kind() == LinkKind::Pr)
}

fn space(space: &SpaceFacts) -> (Entity, Selector) {
    let entity = Entity::Space {
        id: space.id.clone(),
        name: space.name.clone(),
    };
    (entity, Selector::Space(space.number))
}

fn repository(found: FoundRepository) -> (Entity, Selector) {
    let selector = Selector::Repository(found.number);
    let (id, name) = (found.id, found.name);
    (Entity::Repository { id, name }, selector)
}

/// The refusal of `current`, which names nothing, for `why`.
fn none(current: Current, why: &str) -> anyhow::Error {
    let message = format!("`{current}` names nothing here: {why}");
    Refusal::new(Reason::NotFound, message).into()
}

#[cfg(test)]
mod tests;
