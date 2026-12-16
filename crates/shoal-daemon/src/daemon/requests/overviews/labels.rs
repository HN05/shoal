use super::Manager;
use anyhow::{Result, ensure};
use shoal_daemon_base::callers::{Caller, reach::Question};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    labels::{Group, Owner, Query, Report, Source, Sources},
    protocol::ConfigTarget,
    space_names::SpaceSelector,
};
use shoal_resolver::{
    daemon::{Alerts, NumberedItems, SpaceFacts, Spaces},
    states,
};
use shoal_selectors::Selector;

mod forge;
mod machines;
mod spaces;
mod worktrees;

pub(in crate::daemon::requests) async fn query(
    manager: &Manager,
    caller: &Caller,
    context: Option<&SpaceId>,
    query: Query,
) -> Result<Report> {
    if let Some(space) = context {
        manager
            .coordination
            .ensure_reaches_named(
                manager,
                caller,
                space,
                "cannot read this space".into(),
                Question::Read,
            )
            .await?;
    }
    let inventory = Inventory {
        manager,
        caller,
        context,
    };
    match query {
        Query::Target(target) => inventory.groups(&target).await,
        Query::Count | Query::Suggest => {
            Ok(inventory.counts(matches!(query, Query::Suggest)).await)
        }
    }
}

fn split(path: &str) -> (&str, Option<&str>) {
    let last = path.rsplit_once('/').map_or(0, |(head, _)| head.len() + 1);
    match path[last..].find(':') {
        Some(at) => (&path[..last + at], Some(&path[last + at + 1..])),
        None => (path, None),
    }
}

struct Inventory<'a> {
    manager: &'a Manager,
    caller: &'a Caller,
    context: Option<&'a SpaceId>,
}

impl Inventory<'_> {
    async fn counts(&self, suggest: bool) -> Report {
        let reads = ["s", "m", "r", "w", "config", "a", "forge"].map(|kind| async move {
            let mut report = Report::default();
            let read = self.all_of(kind, &mut report);
            let complete = if suggest {
                // Leave time for the shell to receive local results within its 500 ms limit.
                tokio::time::timeout(std::time::Duration::from_millis(300), read)
                    .await
                    .is_ok_and(|result| result.is_ok())
            } else {
                read.await.is_ok()
            };
            if !complete {
                report.partial.push(kind.to_owned());
            }
            report
        });
        let mut report = Report::default();
        for part in futures_util::future::join_all(reads).await {
            report.entities.extend(part.entities);
            report.partial.extend(part.partial);
        }
        report.aggregate();
        report
    }

    async fn all_of(&self, kind: &str, report: &mut Report) -> Result<()> {
        match kind {
            "s" => self.spaces(None, "", report).await,
            "config" => {
                report.entities.extend(self.configured("").await?);
                Ok(())
            }
            "forge" => self.forge(None, "", report).await,
            _ => self.collect(kind, report).await,
        }
    }

    async fn groups(&self, target: &str) -> Result<Report> {
        let mut report = Report::default();
        let (path, conditions) = split(target);
        self.collect(path, &mut report).await?;
        if let Some(conditions) = conditions {
            report.entities.retain(|entity| entity.matches(conditions));
        }
        Ok(report)
    }

    async fn collect(&self, path: &str, report: &mut Report) -> Result<()> {
        let (parent, word) = path
            .rsplit_once('/')
            .map_or((None, path), |(owner, word)| (Some(owner), word));
        let is = |prefix| word == prefix || numbered(word, prefix);
        let forge = is("pr") || is("i") || is("ci");
        ensure!(
            parent.is_none() || is("s") || is("t") || forge,
            "unsupported label path {path}"
        );
        if is("s") || is("t") {
            self.spaces(parent, word, report).await?;
        } else if is("m") || word == "m." {
            report.entities.extend(
                self.machines(word)
                    .await?
                    .into_iter()
                    .map(|(_, group)| group),
            );
        } else if is("r") {
            report.entities.extend(self.repositories(word).await?);
        } else if is("w") {
            self.worktrees(word, report).await?;
        } else if word.starts_with("profile.") || word.starts_with("resource.") {
            report.entities.extend(self.configured(word).await?);
        } else if is("a") {
            self.alerts(word, report).await?;
        } else if forge {
            self.forge(parent, word, report).await?;
        } else {
            anyhow::bail!("unknown label target {path}");
        }
        ensure!(
            !report.entities.is_empty()
                || ["s", "r", "w", "m", "t", "i", "pr", "ci", "a"].contains(&word),
            "no readable entity {path}"
        );
        Ok(())
    }

    async fn repositories(&self, word: &str) -> Result<Vec<Group>> {
        let mut groups = Vec::new();
        for repo in self
            .manager
            .coordination
            .visible_repositories(self.manager, self.caller)
            .await?
        {
            let selector = Selector::Repository(repo.number).to_string();
            if !selected(word, "r", &selector) {
                continue;
            }
            let stack = self.stack(ConfigTarget::Repository(repo.id.into())).await?;
            let mut group = Group::new(selector, Owner::Repository, stack.repository_labels());
            if repo.shared_url.is_some() {
                group.state("shared");
            }
            groups.push(group);
        }
        Ok(groups)
    }

    async fn stack(&self, target: ConfigTarget) -> Result<shoal_core::config::resolve::Stack> {
        let config = self.manager.config();
        let layers = self
            .manager
            .repositories
            .config_layers_from(self.manager, target, &config)
            .await?;
        config.stack(&layers)
    }

    async fn context_repository(&self) -> Result<Option<shoal_ids::repository_ids::RepositoryId>> {
        let Some(id) = self.context else {
            return self
                .manager
                .coordination
                .caller_repository(self.caller)
                .await;
        };
        let space = self.manager.spaces.space(&SpaceSelector::id(id)).await?;
        if let Some(repository) = space.repository_id() {
            self.manager
                .coordination
                .own_repository(
                    self.manager,
                    self.caller,
                    &repository.into(),
                    "scoped processes read only their own repository's settings",
                )
                .await?;
        }
        Ok(space.repository_id().cloned())
    }

    async fn configured(&self, word: &str) -> Result<Vec<Group>> {
        let target = match (self.context, self.context_repository().await?) {
            (Some(id), _) => ConfigTarget::Space(SpaceSelector::id(id)),
            (None, Some(id)) => ConfigTarget::Repository(id.into()),
            (None, None) => ConfigTarget::Global,
        };
        let stack = self.stack(target).await?;
        let mut groups = Vec::new();
        for (kind, prefix, names) in [
            (Owner::Profile, "profile", stack.profile_labels()),
            (Owner::Resource, "resource", stack.resource_labels()),
        ] {
            for (name, labels) in names {
                let selector = format!("{prefix}.{name}");
                if word.is_empty() || word == selector {
                    groups.push(Group::new(selector, kind, labels));
                }
            }
        }
        Ok(groups)
    }

    async fn alerts(&self, word: &str, report: &mut Report) -> Result<()> {
        for alert in Alerts::held(self.manager, self.caller).await? {
            let selector = Selector::Alert(alert.id.unsigned_abs()).to_string();
            if selected(word, "a", &selector) {
                let mut group = Group::new(selector, Owner::Alert, Sources::default());
                group.state(states::of_alert(alert.read).name());
                report.entities.push(group);
            }
        }
        Ok(())
    }
}

fn selected(word: &str, kind: &str, selector: &str) -> bool {
    word.is_empty() || word == kind || word == selector
}

fn numbered(word: &str, prefix: &str) -> bool {
    word.strip_prefix(prefix)
        .is_some_and(|suffix| suffix.parse::<u64>().is_ok())
}
