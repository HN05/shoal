//! The skills Shoal's daemon keeps installed in the skill directories of the
//! AI tools on this machine, the built-in ones and those of the configured
//! sources, as `docs/design/modes.md` describes.
use std::{
    collections::BTreeMap,
    ffi::OsString,
    path::PathBuf,
    sync::{Arc, Mutex},
};

use anyhow::Result;
use shoal_core::{
    ai::SkillDirectory,
    config::{Effective, repo::ConfigLayers, sources::EnabledSource},
    skills::BUILT_IN,
};
use shoal_daemon_base::{config_state::ConfigState, log, notifications::Notifications};
use shoal_protocol::{agent::Agent, skills::SkillOrigin};

pub use change::{Planned, Planning};
use clones::Clones;
use reach::Reach;
use skill::Skill;
use status::Statuses;
use supply::Gathered;

mod alerts;
mod change;
mod clones;
mod decide;
mod directory;
mod fetch;
mod listing;
mod pass;
mod reach;
mod read;
mod record;
mod select;
mod skill;
mod status;
mod supply;

pub struct Skills {
    config: Arc<ConfigState>,
    notifications: Arc<Notifications>,
    home: PathBuf,
    /// Where the daemon's own environment puts the AI tools' config, which
    /// a launch inherits unless its space or tool sets it.
    environment: BTreeMap<String, OsString>,
    /// Where this build may write skills.
    reach: Reach,
    clones: Clones,
    /// Where an edit of a Git source is made and a change's diff drawn.
    edits_directory: PathBuf,
    statuses: Mutex<Statuses>,
    /// Keeps two passes from writing one directory at once, and a fetch
    /// from changing a clone while a pass reads it.
    passes: tokio::sync::Mutex<()>,
    /// Keeps two changes from writing the sources at once.
    edits: tokio::sync::Mutex<()>,
}

impl Skills {
    pub fn new(
        config: Arc<ConfigState>,
        notifications: Arc<Notifications>,
        home: PathBuf,
        environment: BTreeMap<String, OsString>,
        source_clones: PathBuf,
        edits_directory: PathBuf,
    ) -> Self {
        Self {
            reach: Reach::of(&home),
            config,
            notifications,
            home,
            environment,
            clones: Clones::new(source_clones),
            edits_directory,
            statuses: Mutex::new(Statuses::default()),
            passes: tokio::sync::Mutex::new(()),
            edits: tokio::sync::Mutex::new(()),
        }
    }

    /// Install the skills for every AI tool that receives them under the
    /// global config.
    pub async fn install_everywhere(&self) {
        if !self.reach.writes() {
            return;
        }
        match self.directories() {
            Ok(directories) => self.install(directories).await,
            Err(error) => log!("skills: {error:#}"),
        }
    }

    /// Install the skills for `agent`'s AI tool before it launches
    /// under `settings`, its space's, with `environment` over the daemon's,
    /// so it never starts on an old copy; the skill directory the tool
    /// reads there, if it receives skills.
    pub async fn install_for(
        &self,
        agent: &Agent,
        settings: &Effective,
        environment: &BTreeMap<String, OsString>,
    ) -> Option<SkillDirectory> {
        let mut launch = self.environment.clone();
        launch.extend(
            environment
                .iter()
                .map(|(name, value)| (name.clone(), value.clone())),
        );
        let directory = shoal_core::skills::launch_directory(settings, agent, &launch, &self.home)
            .unwrap_or_else(|error| {
                log!("skills for {agent}: {error:#}");
                None
            })?;
        self.install_in(agent, directory.clone()).await;
        Some(directory)
    }

    /// Install the skills in `directory`, where `agent`'s AI tool
    /// read them when it launched, before it starts again there.
    pub async fn install_in(&self, agent: &Agent, directory: SkillDirectory) {
        if self.reach.writes() {
            let tool = agent.name().to_owned();
            self.install(BTreeMap::from([(tool, directory)])).await;
        }
    }

    /// Install the built-in skills and the sources' in `directories`, and
    /// tell the user of each problem that keeps one out.
    async fn install(&self, directories: BTreeMap<String, SkillDirectory>) {
        let _pass = self.passes.lock().await;
        let Some(Gathered { selection, reads }) = self.gather().await else {
            return;
        };
        self.report_reads(reads).await;
        self.report_clashes(&selection.clashes).await;
        let reach = self.reach.clone();
        let installed = tokio::task::spawn_blocking(move || {
            let shadowed =
                pass::install(directories, &selection.skills, selection.complete, &reach);
            (shadowed, selection.origins)
        });
        match installed.await {
            Ok((shadowed, origins)) => self.report_shadowed(shadowed, &origins).await,
            Err(error) => log!("skills: {error}"),
        }
    }

    /// Alert of each clash the user has not heard of.
    async fn report_clashes(&self, clashes: &BTreeMap<String, SkillOrigin>) {
        let new = self.lock_statuses().new_clashes(clashes);
        for (name, clash) in new {
            self.notify(alerts::clash(&name, &clash)).await;
        }
    }

    /// Alert of each skill a local one came to take the place of.
    async fn report_shadowed(
        &self,
        shadowed: Vec<pass::Shadowed>,
        origins: &BTreeMap<String, SkillOrigin>,
    ) {
        for pass::Shadowed { skill, directory } in shadowed {
            let origin = origins.get(&skill);
            self.notify(alerts::shadowed(&skill, origin, &directory))
                .await;
        }
    }

    /// What the built-in skills and the enabled sources supply now; `None`
    /// when the config's sources cannot be read.
    pub(crate) async fn gather(&self) -> Option<Gathered> {
        let sources = self.enabled_sources()?;
        let clones = self.clones.clone();
        let built_in = BUILT_IN.iter().map(Skill::built_in).collect();
        let gathered =
            tokio::task::spawn_blocking(move || supply::gather(built_in, &sources, &clones));
        gathered.await.map_err(|error| log!("skills: {error}")).ok()
    }

    /// Record each source's read outcome, alerting of a new error.
    async fn report_reads(&self, reads: Vec<(String, Option<String>)>) {
        for (source, error) in reads {
            let new = self
                .lock_statuses()
                .source(&source)
                .read
                .record(error.clone());
            if let (true, Some(error)) = (new, error) {
                self.notify(alerts::read_failed(&source, &error)).await;
            }
        }
    }

    /// The sources the global config enables; `None`, logged, when its
    /// values do not check, which validation refuses on load.
    pub(crate) fn enabled_sources(&self) -> Option<Vec<EnabledSource>> {
        let config = self.config.current();
        shoal_core::config::sources::enabled(&config.machine.sources, &self.home)
            .map_err(|error| log!("skill sources: {error:#}"))
            .ok()
    }

    pub(crate) fn lock_statuses(&self) -> std::sync::MutexGuard<'_, Statuses> {
        self.statuses
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub(crate) async fn notify(&self, alert: shoal_daemon_base::alerts::NewAlert) {
        self.notifications.notify_user(alert).await;
    }

    /// The skill directory of each AI tool that receives skills under the
    /// current global config.
    pub(crate) fn directories(&self) -> Result<BTreeMap<String, SkillDirectory>> {
        let settings = self.config.current().resolve(&ConfigLayers::default())?;
        shoal_core::skills::directories(&settings, &self.environment, &self.home)
    }
}

/// Fetch every source and install at startup, which an upgrade causes,
/// and again after each config reload; between them, fetch each Git source
/// as it falls due, and install once one's files change.
pub async fn run(skills: Arc<Skills>) {
    let mut reloads = skills.config.watch();
    loop {
        skills.fetch_sources(true).await;
        skills.install_everywhere().await;
        loop {
            let next = skills.next_fetch();
            let due = async {
                match next {
                    Some(at) => tokio::time::sleep_until(at).await,
                    None => std::future::pending().await,
                }
            };
            tokio::select! {
                changed = reloads.changed() => {
                    if changed.is_err() {
                        return;
                    }
                    break;
                }
                () = due => {
                    if skills.fetch_sources(false).await {
                        skills.install_everywhere().await;
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
shoal_core::prepare_test_process!();
