use std::collections::HashMap;

use anyhow::Result;
use shoal_daemon_base::blockers::{Lookup, Lookups, Target};
use shoal_forge_types::items::{link::LinkKind, reference::ItemRef};
use shoal_ids::space_ids::SpaceId;
use shoal_links::wait::followed::seen_item;
use shoal_protocol::{state::BlockerKind, time::UnixTime};
use shoal_spaces::{
    follow_ups::FollowUps,
    progress::{
        assignments::{self, Waits},
        blocker_sections::listed_items,
    },
};
use shoal_store::State;

use crate::daemon::{Manager, log};

type Assignments = HashMap<SpaceId, Waits>;

impl Manager {
    pub(super) async fn assignment_blockers(&self) -> Assignments {
        let state = self.store.state();
        let mut spaces = assignments::held_spaces(&state);
        spaces.extend(shoal_links::issue::details::all(&state).map(|(id, _)| id.clone()));
        let mut work = Assignments::new();
        for id in spaces {
            if shoal_spaces::spaces::done::is_done(&state, &id) {
                continue;
            }
            match self.implements(&id).await {
                Ok(true) => {
                    if let Some(issues) = dependencies(&state, &id) {
                        work.insert(id, issues);
                    }
                }
                Ok(false) => {
                    work.insert(id, Waits::new());
                }
                Err(error) => log!("cannot check the mode of {id} for issue blockers: {error:#}"),
            }
        }
        work
    }

    async fn implements(&self, id: &SpaceId) -> Result<bool> {
        let space = self.spaces.space_by_id(id).await?;
        let Some(mode) = &space.mode else {
            return Ok(false);
        };
        let settings = self.repositories.space_settings(self, &space).await?;
        Ok(settings
            .modes
            .get(mode.as_str())
            .is_some_and(|mode| mode.implements))
    }

    pub(super) async fn update_assignments(
        &self,
        work: Assignments,
        lookups: &Lookups,
    ) -> Result<()> {
        let mut changes = Vec::new();
        for (id, issues) in work {
            let state = self.store.state();
            let previous = assignments::current(&state, &id);
            if issues.is_empty() && previous.is_empty() {
                continue;
            }
            let found = self.resolved_dependencies(&id, &issues, lookups).await?;
            let waits = assignments::still_waiting(issues.clone(), &found, &previous);
            if waits != previous {
                changes.push((id, issues, waits));
            }
        }
        if changes.is_empty() {
            return Ok(());
        }
        let now = UnixTime::now();
        let follow = self
            .store
            .write(move |tx| {
                let mut follow = FollowUps::default();
                for (id, issues, waits) in changes {
                    let state = tx.state();
                    if !shoal_store::spaces::exists(&state, &id)
                        || (!issues.is_empty()
                            && dependencies(&state, &id).as_ref() != Some(&issues))
                    {
                        continue;
                    }
                    follow = follow.and(assignments::record(tx, &id, waits, now)?);
                }
                Ok(follow)
            })
            .await?;
        self.spaces.follow_up(self, follow).await
    }

    async fn resolved_dependencies(
        &self,
        id: &SpaceId,
        issues: &Waits,
        lookups: &Lookups,
    ) -> Result<Lookups> {
        let repo = shoal_store::spaces::repository_of(&self.store.state(), id);
        let mut resolved = Lookups::new();
        for target @ (kind, url) in issues.values().flatten() {
            let Some(found) = lookups.get(target) else {
                continue;
            };
            if !matches!(found, Lookup::Cleared(_))
                && let Some(done) = self
                    .agents
                    .cleared_locally(self, repo.as_ref(), *kind, url)
                    .await?
            {
                resolved.insert(target.clone(), Lookup::Cleared(done));
            } else {
                resolved.insert(target.clone(), found.clone());
            }
        }
        Ok(resolved)
    }
}

fn dependencies(state: &State, id: &SpaceId) -> Option<Waits> {
    let mut issues = Waits::new();
    for issue in shoal_links::linked::assigned_urls(state, id).ok()? {
        let snapshot = seen_item(state, id, issue.url())?;
        let (body, native) = snapshot.issue_dependencies()?;
        issues.insert(issue.to_string(), targets(body, native));
    }
    Some(issues)
}

fn targets(body: &str, native: &[String]) -> Vec<Target> {
    let mut targets = Vec::new();
    let dependencies = native.iter().filter_map(|url| url.parse::<ItemRef>().ok());
    for item in dependencies.chain(listed_items(body)) {
        let kind = match item.kind() {
            LinkKind::Issue => BlockerKind::Issue,
            LinkKind::Pr => BlockerKind::Pr,
            LinkKind::Ci => continue,
        };
        let target = (kind, item.to_string());
        if !targets.contains(&target) {
            targets.push(target);
        }
    }
    targets
}
