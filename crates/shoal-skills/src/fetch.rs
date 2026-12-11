//! Fetching the Git sources as they fall due, and forgetting the sources the
//! config no longer enables.
use std::{collections::BTreeSet, time::Duration};

use anyhow::{Context, Result};
use shoal_core::config::sources::{EnabledSource, Location};
use shoal_daemon_base::log;
use shoal_protocol::time::UnixTime;
use shoal_refs::BranchName;
use tokio::time::Instant;

use crate::{Skills, alerts};

/// One Git source to fetch, as the config names it.
struct Fetch<'a> {
    name: &'a str,
    url: &'a str,
    branch: Option<&'a BranchName>,
    every: Duration,
}

impl Skills {
    /// Fetch each Git source that is due, or every one with `all`, and
    /// forget the sources the config no longer enables; whether any
    /// source's files changed.
    pub(crate) async fn fetch_sources(&self, all: bool) -> bool {
        let Some(sources) = self.enabled_sources().filter(|_| self.reach.writes()) else {
            return false;
        };
        let enabled: BTreeSet<String> = sources.iter().map(|source| source.name.clone()).collect();
        self.lock_statuses().retain(&enabled);
        let mut changed = false;
        for source in &sources {
            let Location::Git {
                url,
                branch,
                fetch_every,
            } = &source.location
            else {
                self.lock_statuses().source(&source.name).forget_fetch();
                continue;
            };
            let due = all
                || self
                    .lock_statuses()
                    .source(&source.name)
                    .due(Instant::now());
            if due {
                let fetch = Fetch {
                    name: &source.name,
                    url,
                    branch: branch.as_ref(),
                    every: *fetch_every,
                };
                changed |= self.fetch_and_record(fetch).await.unwrap_or(false);
            }
        }
        self.remove_other_clones(&sources).await;
        changed
    }

    /// Fetch `source` now, when it is a Git source, and install once its
    /// files changed, so a change reads and writes what its remote has.
    pub(crate) async fn refresh(&self, source: &EnabledSource) -> Result<()> {
        let Location::Git {
            url,
            branch,
            fetch_every,
        } = &source.location
        else {
            return Ok(());
        };
        let fetch = Fetch {
            name: &source.name,
            url,
            branch: branch.as_ref(),
            every: *fetch_every,
        };
        if self.fetch_and_record(fetch).await? {
            self.install_everywhere().await;
        }
        Ok(())
    }

    /// Fetch one source, record the outcome and when it is due again, and
    /// alert of a new error; whether its files changed.
    async fn fetch_and_record(&self, fetch: Fetch<'_>) -> Result<bool> {
        let started = Instant::now();
        let fetched = self.fetch_source(fetch.name, fetch.url, fetch.branch).await;
        let error = fetched.as_ref().err().map(|error| format!("{error:#}"));
        let new = {
            let mut statuses = self.lock_statuses();
            let status = statuses.source(fetch.name);
            status.next_fetch = Some(started + fetch.every);
            if error.is_none() {
                status.last_fetch = Some(UnixTime::now());
            }
            status.fetch.record(error.clone())
        };
        if let (true, Some(error)) = (new, error) {
            self.notify(alerts::fetch_failed(fetch.name, &error)).await;
        }
        fetched.with_context(|| format!("fetch skill source {}", fetch.name))
    }

    /// Remove each clone whose source is no Git source of `sources`.
    async fn remove_other_clones(&self, sources: &[EnabledSource]) {
        let git = (sources.iter())
            .filter(|source| matches!(source.location, Location::Git { .. }))
            .map(|source| source.name.clone())
            .collect();
        let _pass = self.passes.lock().await;
        let removed = (self.clones.removals(&git)).and_then(|plan| self.clones.remove(plan));
        if let Err(error) = removed {
            log!("skill sources: {error:#}");
        }
    }

    /// Fetch the Git source `name` in its turn, and put what came in place
    /// once no pass reads its clone; whether its files changed.
    async fn fetch_source(
        &self,
        name: &str,
        url: &str,
        branch: Option<&BranchName>,
    ) -> Result<bool> {
        let turn = self.clones.turn(name).await;
        let fetched = self.clones.fetch(&turn, url, branch).await?;
        let _pass = self.passes.lock().await;
        self.clones.apply(&turn, fetched).await
    }

    /// When the next Git source is due to be fetched.
    pub(crate) fn next_fetch(&self) -> Option<Instant> {
        self.lock_statuses().next_fetch()
    }
}
