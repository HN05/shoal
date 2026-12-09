//! What a launch on a machine starts in each of its repositories and
//! outside one: the agents it can launch, its default agent and its modes,
//! which its capacity reports carry.
use std::{collections::BTreeMap, ffi::OsString};

use anyhow::Result;
use shoal_core::config::modes;
use shoal_protocol::placement::snapshot::{Launches, Registered};

use super::summaries::Origins;
use crate::{Hub, config::Effective, daemon::Daemon};

/// What a launch on a machine starts: in each of its repositories, by
/// origin, and outside one.
#[derive(Debug, Default)]
pub(super) struct Launchable {
    pub repositories: Vec<Registered>,
    pub launches: Launches,
}

/// The settings a launch starts under outside a repository, and in each
/// repository by its origin; none for a repository whose settings do not
/// resolve.
struct Settings {
    global: Effective,
    repositories: Vec<(String, Option<Effective>)>,
}

impl Hub {
    /// What a launch on this machine starts now, under the settings each
    /// launch starts under, finding agents' programs on the daemon's `PATH`.
    pub(super) async fn launchable(
        &self,
        daemon: &dyn Daemon,
        origins: &mut Origins,
    ) -> Result<Launchable> {
        let settings = self.launch_settings(daemon, origins).await?;
        let path = shoal_protocol::env::inherited_path().to_owned();
        Ok(tokio::task::spawn_blocking(move || launchable_by(&settings, &path)).await?)
    }

    /// The settings a launch starts under outside a repository and in each
    /// of this machine's repositories that has an origin. A repository whose
    /// settings do not resolve launches nothing, as a launch there fails too.
    async fn launch_settings(
        &self,
        daemon: &dyn Daemon,
        origins: &mut Origins,
    ) -> Result<Settings> {
        let global = (self.config.current())
            .resolve_with_template_files(&Default::default(), &self.paths)?;
        let mut repositories = Vec::new();
        for repository in daemon.registrations().repositories().await? {
            let Some(origin) = origins.of(&repository).await.origin else {
                continue;
            };
            let settings = daemon
                .settings()
                .repository_settings(&repository.id)
                .await
                .ok();
            repositories.push((origin, settings));
        }
        Ok(Settings {
            global,
            repositories,
        })
    }
}

/// What a launch under each of `settings` starts, finding agents' programs
/// on `path`. Two registrations of one origin launch the agents either
/// does, in the modes of the first whose settings resolve.
fn launchable_by(settings: &Settings, path: &OsString) -> Launchable {
    let mut by_origin: BTreeMap<&str, Vec<&Effective>> = BTreeMap::new();
    for (origin, settings) in &settings.repositories {
        by_origin.entry(origin).or_default().extend(settings);
    }
    let repositories = (by_origin.into_iter())
        .map(|(origin, settings)| Registered {
            origin: origin.to_owned(),
            launches: launches_under(&settings, path),
            ..Registered::default()
        })
        .collect();
    Launchable {
        repositories,
        launches: launches_under(&[&settings.global], path),
    }
}

/// What a launch under the first of `settings` starts, with the agents any
/// of them names whose programs `path` finds, sorted; nothing without
/// settings.
fn launches_under(settings: &[&Effective], path: &OsString) -> Launches {
    let Some(first) = settings.first() else {
        return Launches::default();
    };
    let installed = |settings: &&Effective| crate::agents::installed_agents(settings, path);
    let mut agents: Vec<String> = (settings.iter().flat_map(installed))
        .map(|agent| agent.name().to_owned())
        .collect();
    agents.sort();
    agents.dedup();
    let default_agent = first.agent.default.as_ref();
    Launches {
        agents,
        default_agent: default_agent.map(|agent| agent.name().to_owned()),
        modes: modes::placed(&first.modes),
    }
}

#[cfg(test)]
mod tests;
