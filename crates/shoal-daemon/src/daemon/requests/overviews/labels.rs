use super::Manager;
use anyhow::{Result, ensure};
use shoal_daemon_base::callers::{Caller, reach::Question};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    labels::{Group, Owner, Report, Source, Sources},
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

pub(in crate::daemon::requests) async fn read(
    manager: &Manager,
    caller: &Caller,
    context: Option<&SpaceId>,
    target: Option<&str>,
) -> Result<Report> {
    let mut report = Report::default();
    let (path, conditions) = split(target.unwrap_or(""));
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
    inventory.collect(path, &mut report).await?;
    if let Some(conditions) = conditions {
        report.entities.retain(|entity| entity.matches(conditions));
    }
    if target.is_none() {
        report.aggregate();
    }
    Ok(report)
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
    async fn collect(&self, path: &str, report: &mut Report) -> Result<()> {
        let all = path.is_empty();
        let (parent, word) = path
            .rsplit_once('/')
            .map_or((None, path), |(owner, word)| (Some(owner), word));
        ensure!(
            parent.is_none()
                || ["s", "t", "pr", "i", "ci"]
                    .iter()
                    .any(|prefix| word == *prefix || numbered(word, prefix)),
            "unsupported label path {path}"
        );
        let mut requested = false;
        if all || word == "s" || numbered(word, "s") || word == "t" || numbered(word, "t") {
            self.spaces(parent, word, report).await?;
            requested = true;
        }
        if all || word == "m" || numbered(word, "m") || word == "m." {
            report.entities.extend(
                self.machines(word)
                    .await?
                    .into_iter()
                    .map(|(_, group)| group),
            );
            requested = true;
        }
        if all || word == "r" || numbered(word, "r") {
            report.entities.extend(self.repositories(word).await?);
            requested = true;
        }
        if all || word == "w" || numbered(word, "w") {
            report.entities.extend(self.worktrees(word).await?);
            requested = true;
        }
        if all || word.starts_with("profile.") || word.starts_with("resource.") {
            report.entities.extend(self.configured(word).await?);
            requested = true;
        }
        if all || word == "a" || numbered(word, "a") {
            if let Err(error) = self.alerts(word, report).await {
                if !all {
                    return Err(error);
                }
                report.partial.push("a".into());
            }
            requested = true;
        }
        if all
            || ["pr", "i", "ci"]
                .iter()
                .any(|prefix| word == *prefix || numbered(word, prefix))
        {
            self.forge(parent, word, report).await?;
            requested = true;
        }
        ensure!(requested, "unknown label target {path}");
        ensure!(
            all || !report.entities.is_empty()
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
