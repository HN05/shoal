use super::{Caller, Manager, ManualCleanup, Recovery, Request};
use anyhow::{Result, ensure};
use shoal_core::{caches::Layout, fsutil::off_runtime};
use shoal_protocol::{
    cleanup::{CacheCleanup, CachePlan, Emptying},
    model::Repository,
};
use std::{io, os::unix::fs::MetadataExt, path::PathBuf};

pub(super) async fn clean(
    manager: &Manager,
    caller: &Caller,
    request: &Request,
    recovery: &mut Recovery,
    report: &mut ManualCleanup,
) -> Result<Vec<PathBuf>> {
    let mut repositories = authorized_repositories(manager, caller, request).await?;
    if let Some(plan) = &request.confirmed {
        repositories.retain(|repo| plan.caches.contains_key(&repo.id));
        ensure!(
            repositories.len() == plan.caches.len(),
            "a repository left the cleanup selection. Preview cleanup again"
        );
    }
    let mut paths = Vec::new();
    for repo in repositories {
        let result = clean_repository(manager, &repo, request, recovery).await;
        let emptying = match result {
            Ok(None) => continue,
            Ok(Some(outcome)) => outcome,
            Err(error) => Emptying::Failed {
                error: format!("{error:#}"),
            },
        };
        paths.push(Layout::of(&repo).root().to_owned());
        report.caches.push(CacheCleanup {
            repository: repo.display_name().to_owned(),
            repository_id: repo.id,
            emptying,
        });
    }
    Ok(paths)
}

async fn authorized_repositories(
    manager: &Manager,
    caller: &Caller,
    request: &Request,
) -> Result<Vec<Repository>> {
    let repository = match &request.repository {
        Some(selector) => Some(manager.repositories.repository(selector).await?),
        None => None,
    };
    let id = repository.as_ref().map(|repo| repo.id.clone());
    manager
        .coordination
        .administer(manager, caller, request, id)
        .await?;
    Ok(match repository {
        Some(repo) => vec![repo],
        None => manager.repositories.list(),
    })
}

async fn clean_repository(
    manager: &Manager,
    repo: &Repository,
    request: &Request,
    recovery: &mut Recovery,
) -> Result<Option<Emptying>> {
    let layout = Layout::of(repo);
    let plan = off_runtime::run(move || layout.plan()).await?;
    if let Some(confirmed) = &request.confirmed {
        ensure!(
            plan.as_ref() == confirmed.caches.get(&repo.id),
            "shared caches changed since preview. Preview cleanup again"
        );
    }
    let Some(plan) = plan else {
        return Ok(None);
    };
    let preview = request.confirmed.is_none();
    let result = manager
        .repositories
        .clean_caches(repo, plan.clone(), preview)
        .await?;
    if preview && matches!(result, Emptying::Emptied { .. }) {
        let measured = plan.clone();
        if let Ok(bytes) = off_runtime::run_io(move || estimate(measured)).await {
            recovery.cache_estimates.insert(repo.id.clone(), bytes);
        }
        recovery.plan.caches.insert(repo.id.clone(), plan);
    }
    Ok(Some(result))
}

fn estimate(plan: CachePlan) -> io::Result<u64> {
    let mut pending: Vec<_> = plan
        .inodes
        .keys()
        .map(|name| plan.path.join(name))
        .collect();
    let mut bytes = 0u64;
    while let Some(path) = pending.pop() {
        let metadata = path.symlink_metadata()?;
        if metadata.dev() != plan.device {
            continue;
        }
        if metadata.is_dir() {
            for entry in path.read_dir()? {
                pending.push(entry?.path());
            }
        } else if metadata.nlink() == 1 {
            bytes = bytes.saturating_add(metadata.blocks().saturating_mul(512));
        }
    }
    Ok(bytes)
}
