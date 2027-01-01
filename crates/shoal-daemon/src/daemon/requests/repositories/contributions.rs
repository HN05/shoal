use std::sync::Arc;

use std::ffi::OsStr;

use anyhow::Result;
use shoal_ids::repository_ids::RepositoryId;
use tokio::net::UnixStream;

use shoal_core::config::Effective;
use shoal_git as git;
use shoal_protocol::{
    agent::Agent,
    model::{Contribution, Repository},
};
use shoal_repositories::contributions::holds::ContributionHold;

use crate::daemon::{
    Manager,
    answer::{self, OperationGuard},
};
use crate::protocol::{self, Body, Response};

pub(in crate::daemon) async fn register(
    stream: UnixStream,
    request_id: u64,
    manager: Arc<Manager>,
    (source, name): (String, Option<String>),
    guard: OperationGuard,
) -> Result<()> {
    let registered = manager
        .repositories
        .register_contribution(source, name)
        .await;
    let held = match registered {
        Ok((repository, hold)) => Ok((Body::Contribution(contribution(repository).await), hold)),
        Err(error) => Err(error),
    };
    keep(stream, request_id, held, guard).await
}

pub(in crate::daemon) fn check_agent(
    settings: &Effective,
    agent: Option<&Agent>,
    search_path: &OsStr,
) -> Result<()> {
    let Some(agent) = agent else {
        return Ok(());
    };
    shoal_core::agents::ensure_known(agent, settings)?;
    shoal_core::agents::ensure_installed_on(agent, settings, None, search_path)
}

async fn contribution(repository: Repository) -> Contribution {
    let fork = match repository.contribution {
        true => git::remote_url(&repository.path, git::FORK_REMOTE)
            .await
            .ok(),
        false => None,
    };
    let fork = fork.map(|url| url.trim().to_owned());
    Contribution { repository, fork }
}

pub(in crate::daemon) async fn hold(
    stream: UnixStream,
    request_id: u64,
    manager: Arc<Manager>,
    repository: RepositoryId,
    guard: OperationGuard,
) -> Result<()> {
    let held = manager.repositories.hold_contribution(&repository).await;
    keep(stream, request_id, held.map(|hold| (Body::Ok, hold)), guard).await
}

async fn keep(
    mut stream: UnixStream,
    request_id: u64,
    held: Result<(Body, ContributionHold)>,
    guard: OperationGuard,
) -> Result<()> {
    let (body, _hold) = match held {
        Ok(held) => held,
        Err(error) => {
            let response = Response::new(request_id, answer::failure(&error));
            return protocol::write(&mut stream, &response).await;
        }
    };
    protocol::write(&mut stream, &Response::new(request_id, body)).await?;
    drop(guard);
    answer::hangup(&mut stream).await;
    Ok(())
}

#[cfg(test)]
mod tests;
