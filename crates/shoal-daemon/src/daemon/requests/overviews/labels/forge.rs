use super::*;
use shoal_forge_types::{
    ci::run_action::Run,
    items::{item::Item, link::ItemKind, list::StateFilter},
};
use shoal_protocol::model::Repository;
use shoal_resolver::daemon::Forge;

impl Inventory<'_> {
    pub(super) async fn forge(
        &self,
        parent: Option<&str>,
        word: &str,
        report: &mut Report,
    ) -> Result<()> {
        let repos = self
            .manager
            .coordination
            .visible_repositories(self.manager, self.caller)
            .await?;
        let current = if parent.is_none() && !word.is_empty() {
            let repository =
                label_context::repository(self.manager, self.caller, self.context).await?;
            ensure!(
                repository.is_some() || repos.len() == 1,
                "name the repository for {word}, for example r12/{word}/labels"
            );
            repository
        } else {
            None
        };
        for repo in repos {
            let prefix = Selector::Repository(repo.number).to_string();
            if parent.is_some_and(|p| p != prefix)
                || current.as_ref().is_some_and(|id| *id != repo.id)
            {
                continue;
            }
            self.forge_labels(&repo, &prefix, word, report).await?;
        }
        Ok(())
    }

    async fn forge_labels(
        &self,
        repo: &Repository,
        prefix: &str,
        word: &str,
        report: &mut Report,
    ) -> Result<()> {
        let runs = if word.is_empty() || word.starts_with("ci") || word.starts_with("pr") {
            self.runs(repo, word, report).await?
        } else {
            Vec::new()
        };
        for run in &runs {
            let selector = format!("ci{}", run.id.get());
            if selected(word, "ci", &selector) {
                let mut group = Group::new(
                    format!("{prefix}/{selector}"),
                    Owner::Ci,
                    Sources::default(),
                );
                group.state(states::of_run(run).name());
                report.entities.push(group);
            }
        }
        for (kind, key) in [(ItemKind::Issue, "i"), (ItemKind::Pr, "pr")] {
            if !word.is_empty() && !word.starts_with(key) {
                continue;
            }
            if let Some(number) = word.strip_prefix(key).filter(|s| !s.is_empty()) {
                let item =
                    Forge::item(self.manager, self.caller, &repo.id, kind, number.parse()?).await?;
                report.entities.push(item_group(prefix, &item, &runs));
                continue;
            }
            match Forge::items(self.manager, self.caller, &repo.id, kind, StateFilter::All).await {
                Ok(list) => {
                    if !list.complete {
                        report.partial.push(format!("{prefix}/{key}"));
                    }
                    report.entities.extend(
                        list.members
                            .iter()
                            .map(|item| item_group(prefix, item, &runs)),
                    );
                }
                Err(_) if word.is_empty() => report.partial.push(format!("{prefix}/{key}")),
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }

    async fn runs(&self, repo: &Repository, word: &str, report: &mut Report) -> Result<Vec<Run>> {
        if let Some(id) = word.strip_prefix("ci").filter(|s| !s.is_empty()) {
            let run = Forge::run(self.manager, self.caller, &repo.id, id.parse()?).await?;
            return Ok(vec![run]);
        }
        let selector = format!("{}/ci", Selector::Repository(repo.number));
        match Forge::runs(self.manager, self.caller, &repo.id, None).await {
            Ok(list) => {
                if !list.complete {
                    report.partial.push(selector);
                }
                Ok(list.members)
            }
            Err(error) if word == "ci" => Err(error),
            Err(_) => {
                report.partial.push(selector);
                Ok(Vec::new())
            }
        }
    }
}

fn item_group(prefix: &str, item: &Item, runs: &[Run]) -> Group {
    let kind = match item.kind {
        ItemKind::Issue => Owner::Issue,
        ItemKind::Pr => Owner::Pr,
    };
    let mut group = Group::new(
        format!("{prefix}/{}", item.selector()),
        kind,
        Sources::default(),
    );
    for state in states::of_item(item) {
        group.state(state.name());
    }
    if kind == Owner::Issue && !item.assignees.is_empty() {
        group.state("assigned");
    }
    if kind == Owner::Pr
        && let Some(checks) = states::of_pr_checks(runs, item.number, item.pr.as_ref())
    {
        group.state(checks.name());
    }
    for label in &item.labels {
        group.labels.insert(label, Source::Forge);
    }
    group
}
