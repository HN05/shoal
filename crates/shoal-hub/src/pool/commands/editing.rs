use std::collections::BTreeMap;

use anyhow::{Context as _, Result, bail, ensure};
use shoal_protocol::{
    hub::{
        Member,
        directory::Directory,
        pool::{PoolEntry, PooledTask, PooledWork},
    },
    progress::{Blocker, NamedBlocker},
    protocol::SpaceChange,
    space_names::SpaceSelector,
};
use shoal_store::Write;

use super::{records, waiting};

pub(in crate::pool) fn blocker_repository(
    task: &PooledTask,
    command: &super::Command,
) -> Result<Option<crate::routing::Routed>> {
    let super::Command::Set(change) = command else {
        return Ok(None);
    };
    if task.job().is_some() {
        return Ok(None);
    }
    for target in change.add_blocker.iter().chain(&change.remove_blocker) {
        if NamedBlocker::parse(target)?.numbered().is_some() {
            let origin = task
                .repository
                .as_ref()
                .and_then(|repo| repo.url.clone())
                .context("the start has no repository URL. Use the item's URL")?;
            return Ok(Some(crate::routing::Routed::BlockerRepository {
                space: task.space.clone(),
                origin,
            }));
        }
    }
    Ok(None)
}

pub(super) fn set(
    tx: &Write<'_>,
    hub: &Member,
    entry: &PoolEntry,
    change: SpaceChange,
) -> Result<PooledTask> {
    let directory = if change.edits_blockers() {
        crate::directory::directory_in(&tx.state(), &hub.id)
    } else {
        Directory::default()
    };
    waiting(records::change(tx, &entry.task.space, |task| {
        apply(task, change, &directory).map(Some)
    }))
}

fn apply(mut task: PooledTask, change: SpaceChange, directory: &Directory) -> Result<PooledTask> {
    if change.edits_blockers() {
        edit_blockers(&mut task, &change, directory)?;
    }
    if !change.labels.is_empty() {
        let PooledWork::Start { launch, .. } = &mut task.work else {
            bail!("only a start takes space labels")
        };
        change.labels.apply(&mut launch.labels);
    }
    if let Some(name) = change.name {
        task = task.named(name);
    }
    if let Some(priority) = change.priority {
        task = task.at_priority(priority);
    }
    if !change.agent_settings.is_empty() {
        let PooledWork::Start { launch, .. } = &mut task.work else {
            bail!("only a start takes agent settings")
        };
        launch.agent_settings = change.agent_settings.applied(launch.agent_settings.clone());
    }
    Ok(task)
}

fn edit_blockers(task: &mut PooledTask, change: &SpaceChange, directory: &Directory) -> Result<()> {
    let targets = Targets { task, directory };
    let removed = targets.removals(&change.remove_blocker)?;
    let added = targets.additions(&change.add_blocker)?;
    let PooledWork::Start { launch, edits, .. } = &mut task.work else {
        bail!("only a start takes blockers")
    };
    for (target, blocker) in &removed {
        edits.reasons.remove(target);
        if matches!(blocker, Blocker::Issue(_) | Blocker::Pr(_)) {
            edits.ignored_dependencies.insert(target.clone());
        }
    }
    launch
        .blockers
        .retain(|target| !removed.contains_key(target));
    let reason = change.reason.as_deref().unwrap_or("waiting for this work");
    for target in added {
        edits.reasons.insert(target.clone(), reason.into());
        if !launch.blockers.contains(&target) {
            launch.blockers.push(target);
        }
    }
    edits.revision += 1;
    Ok(())
}

struct Targets<'a> {
    task: &'a PooledTask,
    directory: &'a Directory,
}

impl Targets<'_> {
    fn removals(&self, inputs: &[String]) -> Result<BTreeMap<String, Blocker>> {
        let PooledWork::Start { launch, .. } = &self.task.work else {
            bail!("only a start takes blockers")
        };
        inputs
            .iter()
            .map(|input| {
                let blocker = self.resolve(input, true)?;
                let target = blocker.to_string();
                ensure!(
                    launch.blockers.contains(&target),
                    "no such blocker {input}. Check shoal progress for the space"
                );
                Ok((target, blocker))
            })
            .collect()
    }

    fn additions(&self, inputs: &[String]) -> Result<Vec<String>> {
        inputs
            .iter()
            .map(|input| {
                let blocker = self.resolve(input, false)?;
                ensure!(
                    !matches!(&blocker, Blocker::Space(id) if id == self.task.space.as_str()),
                    "a space cannot block itself"
                );
                Ok(blocker.to_string())
            })
            .collect()
    }

    fn resolve(&self, input: &str, removing: bool) -> Result<Blocker> {
        let named = NamedBlocker::parse(input)?;
        ensure!(named.numbered().is_none(), "use a URL for blocker {input}");
        match named {
            NamedBlocker::Blocker(Blocker::Space(name)) => {
                let selector = SpaceSelector::parse(&name)?;
                if removing && selector.given_id().is_some() {
                    return Ok(Blocker::Space(name));
                }
                let id = space_id(self.directory, &selector)?;
                Ok(Blocker::Space(id.to_string()))
            }
            NamedBlocker::Blocker(blocker) => Ok(blocker),
            NamedBlocker::Resolve(_) => bail!("{input} names its repository. Use the item's URL"),
        }
    }
}

fn space_id<'a>(
    directory: &'a Directory,
    selector: &SpaceSelector,
) -> Result<&'a shoal_ids::space_ids::SpaceId> {
    let listed = directory
        .spaces
        .iter()
        .chain(&directory.pooled)
        .filter(|listed| selector.selects(&listed.space.id, listed.space.number))
        .map(|listed| &listed.space.id);
    let claimed = directory
        .claimed
        .iter()
        .filter(|claim| claim.selected_by(selector))
        .map(|claim| &claim.space);
    let mut matches = listed.chain(claimed);
    let id = matches
        .next()
        .with_context(|| format!("no space or queued agent {selector}"))?;
    ensure!(
        matches.all(|other| other == id),
        "several spaces match {selector}. Use the space ID"
    );
    Ok(id)
}

#[cfg(test)]
mod tests;
