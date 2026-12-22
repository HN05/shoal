use super::super::label_context::{self, Location};
use super::Manager;
use anyhow::{Result, ensure};
use shoal_daemon_base::callers::{Caller, reach::Question};
use shoal_daemon_base::log;
use shoal_protocol::{
    labels::{Group, Owner, Query, Report, Source, Sources},
    protocol::ConfigTarget,
};
use shoal_resolver::{
    daemon::{Alerts, NumberedItems, SpaceFacts, Spaces},
    states,
};
use shoal_selectors::{Kind, Query as Selection, Selector};

mod forge;
mod machines;
mod related;
mod removable;
use related::SelectionSet;
mod spaces;
mod worktrees;

pub(in crate::daemon::requests) async fn query(
    manager: &Manager,
    caller: &Caller,
    context: Option<&Location>,
    query: Query,
) -> Result<Report> {
    if let Some(Location::Space(space)) = context {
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
        Query::Removable(target) => inventory.removable(target).await,
        Query::Target(target) => inventory.groups(&target).await,
        Query::Count => Ok(inventory.counts(None).await),
        Query::Suggest(limit) => Ok(inventory.counts(Some(limit)).await),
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
    context: Option<&'a Location>,
}

impl Inventory<'_> {
    async fn counts(&self, limit: Option<std::time::Duration>) -> Report {
        let suggest = limit.is_some();
        let reads = ["s", "m", "r", "w", "config", "a", "forge"].map(|kind| async move {
            let mut report = Report::default();
            let read = self.all_of(kind, suggest, &mut report);
            let result = if let Some(limit) = limit {
                tokio::time::timeout(limit.min(std::time::Duration::from_secs(30)), read)
                    .await
                    .unwrap_or_else(|error| Err(error.into()))
            } else {
                read.await
            };
            if let Err(error) = result {
                if !suggest {
                    log!("could not collect {kind} labels: {error:#}");
                }
                report.partial.push(kind.to_owned());
            }
            report
        });
        let mut report = Report::default();
        for part in futures_util::future::join_all(reads).await {
            report.entities.extend(part.entities);
            report.partial.extend(part.partial);
        }
        if suggest {
            for entity in &mut report.entities {
                entity.labels.0.retain(|_, sources| {
                    sources
                        .iter()
                        .any(|s| matches!(s, Source::Record | Source::Config(_)))
                });
            }
        }
        report.aggregate();
        report
    }

    async fn all_of(&self, kind: &str, suggest: bool, report: &mut Report) -> Result<()> {
        match kind {
            "a" | "forge" if suggest => Ok(()),
            "w" if suggest => self.worktrees("w", report, false).await,
            "s" if suggest => self.spaces(None, "s", report).await,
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
        let owner = owner(word)?;
        let related = match parent {
            Some(path) => Some(self.related(path, word, report).await?),
            None => None,
        };
        match (owner, related.as_ref()) {
            (Owner::Space | Owner::Thread, selection) => {
                self.spaces(selection, word, report).await?
            }
            (Owner::Machine, None) => report.entities.extend(
                self.machines(word)
                    .await?
                    .into_iter()
                    .map(|(_, group)| group),
            ),
            (Owner::Repository, None) => report.entities.extend(self.repositories(word).await?),
            (Owner::Worktree, None) => self.worktrees(word, report, true).await?,
            (Owner::Profile | Owner::Resource, None) => {
                report.entities.extend(self.configured(word).await?)
            }
            (Owner::Alert, None) => self.alerts(word, report).await?,
            (Owner::Issue | Owner::Pr | Owner::Ci, selection) => {
                self.forge(selection, word, report).await?
            }
            _ => anyhow::bail!("unsupported label path {path}"),
        }
        ensure!(
            !report.entities.is_empty() || word == "w" || Kind::of_prefix(word).is_some(),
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

    async fn configured(&self, word: &str) -> Result<Vec<Group>> {
        let (target, _) = label_context::settings(self.manager, self.caller, self.context).await?;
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

fn owner(word: &str) -> Result<Owner> {
    use shoal_protocol::labels::EditTarget;
    if word == "w" {
        return Ok(Owner::Worktree);
    }
    if let Some(target) = EditTarget::parse(word) {
        return Ok(target.owner());
    }
    Ok(match Selection::parse(word)?.kind() {
        Kind::Space => Owner::Space,
        Kind::Thread => Owner::Thread,
        Kind::Alert => Owner::Alert,
        Kind::Machine => Owner::Machine,
        Kind::Repository => Owner::Repository,
        Kind::Issue => Owner::Issue,
        Kind::Pr => Owner::Pr,
        Kind::Ci => Owner::Ci,
        Kind::Approval | Kind::Post | Kind::Review => {
            anyhow::bail!("unsupported label target {word}")
        }
    })
}
