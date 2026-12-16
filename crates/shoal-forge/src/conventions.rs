pub(crate) mod draft;
pub mod labels;

use std::path::Path;

use anyhow::{Result, bail};
use serde_json::Value;

use crate::transport::{account::Account, api::TransportRequests};
use labels::{LabelRequests, Listed};
use shoal_forge_types::{
    ForgeRepo,
    backends::ForgeKind,
    conventions::labels::{Label, LabelSource},
    items::{item::Item, link::ItemKind},
    numbers::{IssueNumber, PullNumber},
};

#[shoal_forge_derive::forwarded(ForgeKind, dispatch)]
pub(crate) trait Conventions {
    async fn labels(&self, repo: &ForgeRepo, account: &Account) -> Result<Vec<Listed>> {
        let labels = repo.pages(account, &repo.repo_endpoint("labels")).await?;
        Ok(labels
            .into_iter()
            .map(|label| Listed {
                source: self.label_source(&label),
                label,
            })
            .collect())
    }

    fn label_source(&self, _label: &Value) -> LabelSource {
        LabelSource::Repository
    }

    fn exclusive_label(&self, _name: &str, _label: &Value) -> bool {
        false
    }

    fn label_names_fold_case(&self) -> bool {
        false
    }

    fn milestones_endpoint(&self, repo: &ForgeRepo) -> String {
        repo.repo_endpoint("milestones?state=all")
    }

    fn milestone(&self, listed: &Value) -> Option<(String, u64)> {
        Some((listed["title"].as_str()?.to_owned(), listed["id"].as_u64()?))
    }
}

#[shoal_forge_derive::forwarded(ForgeKind, dispatch)]
pub(crate) trait Templates {
    fn template_lookups(&self, kind: ItemKind) -> Vec<(&'static str, Lookup)>;
}

pub fn pull_description(
    body: Option<String>,
    builds_on: Option<PullNumber>,
    issues: &[IssueNumber],
) -> String {
    body.unwrap_or_else(|| {
        let building = builds_on.map(|number| format!("Builds on #{number}"));
        let closing = issues.iter().map(|number| format!("Closes #{number}"));
        building
            .into_iter()
            .chain(closing)
            .collect::<Vec<_>>()
            .join("\n")
    })
}

pub async fn require(
    forge: &ForgeRepo,
    account: &Account,
    kind: ItemKind,
    required: &[String],
    labels: &[String],
) -> Result<()> {
    let missing = missing(required, labels);
    if missing.is_empty() {
        return Ok(());
    }
    // The refusal stands without the choices when they cannot be read.
    let available = forge.labels(account).await.unwrap_or_default();
    bail!(refusal(kind, &missing, &available))
}

/// A failed lookup leaves its warning out rather than failing the change
/// that already happened.
pub async fn warnings(
    forge: &ForgeRepo,
    account: &Account,
    worktree: &Path,
    item: &Item,
    body: Option<&str>,
    required: &[String],
) -> Vec<String> {
    let missing = missing(required, &item.labels);
    let labels = if !missing.is_empty() {
        Some(missing_warning(item, &missing))
    } else if item.labels.is_empty()
        && forge
            .labels(account)
            .await
            .is_ok_and(|labels| !labels.is_empty())
    {
        Some(unlabeled_warning(item))
    } else {
        None
    };
    let template = body.and_then(|body| template_warning(forge, worktree, item, body));
    labels.into_iter().chain(template).collect()
}

pub fn proposal_warnings(
    forge: &ForgeRepo,
    worktree: &Path,
    kind: ItemKind,
    labels: &[String],
    body: &str,
    required: &[String],
) -> Vec<String> {
    let missing = missing(required, labels);
    let labels =
        (!missing.is_empty()).then(|| format!("no label starting with {}", missing.join(", ")));
    let templates = templates(forge.kind(), kind, worktree);
    let template = unmet(&templates, &headings(body))
        .map(|unmet| format!("the description {}", unmet_gap(&unmet)));
    labels.into_iter().chain(template).collect()
}

fn missing<'a>(required: &'a [String], labels: &[String]) -> Vec<&'a str> {
    required
        .iter()
        .filter(|entry| !labels.iter().any(|label| label.starts_with(entry.as_str())))
        .map(String::as_str)
        .collect()
}

fn refusal(kind: ItemKind, missing: &[&str], available: &[Label]) -> String {
    let mut message = format!(
        "a new {} needs a label starting with {} ([{kind}] required_labels); pass --label",
        kind.noun(),
        missing.join(", ")
    );
    let choices: Vec<&Label> = available
        .iter()
        .filter(|label| missing.iter().any(|entry| label.name.starts_with(entry)))
        .collect();
    if !choices.is_empty() {
        message.push_str(" with one of:");
        for label in choices {
            message.push_str(&format!("\n  {}", described(label)));
        }
    }
    message
}

fn missing_warning(item: &Item, missing: &[&str]) -> String {
    format!(
        "{} has no label starting with {}; shoal repo labels lists them and {} adds one",
        item.selector(),
        missing.join(", "),
        edit(item, "--add-label")
    )
}

fn unlabeled_warning(item: &Item) -> String {
    format!(
        "{} has no labels; shoal repo labels lists the repository's labels and {} adds them",
        item.selector(),
        edit(item, "--add-label")
    )
}

fn template_warning(forge: &ForgeRepo, worktree: &Path, item: &Item, body: &str) -> Option<String> {
    let templates = templates(forge.kind(), item.kind, worktree);
    let unmet = unmet(&templates, &headings(body))?;
    Some(unmet_warning(item, &unmet))
}

type Unmet<'a> = (&'a Template, Vec<&'a str>);

fn unmet<'a>(templates: &'a [Template], written: &[String]) -> Option<Vec<Unmet<'a>>> {
    let unmet: Vec<Unmet> = templates
        .iter()
        .map(|template| (template, template.missing(written)))
        .collect();
    let followed = unmet.iter().any(|(_, missing)| missing.is_empty());
    (!unmet.is_empty() && !followed).then_some(unmet)
}

fn unmet_warning(item: &Item, unmet: &[Unmet]) -> String {
    let fix = edit(item, "--body-file");
    format!(
        "the description of {} {}; {fix} rewrites it",
        item.selector(),
        unmet_gap(unmet)
    )
}

fn unmet_gap(unmet: &[Unmet]) -> String {
    match unmet {
        [(template, missing)] => format!(
            "lacks the headings of {}: {}",
            template.path,
            missing.join(", ")
        ),
        several => format!(
            "follows none of the templates {}",
            several
                .iter()
                .map(|(template, _)| template.path.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}

struct Template {
    path: String,
    headings: Vec<String>,
}

impl Template {
    fn missing<'a>(&'a self, written: &[String]) -> Vec<&'a str> {
        self.headings
            .iter()
            .filter(|heading| {
                !written
                    .iter()
                    .any(|text| text.eq_ignore_ascii_case(heading))
            })
            .map(String::as_str)
            .collect()
    }
}

fn templates(forge: ForgeKind, kind: ItemKind, worktree: &Path) -> Vec<Template> {
    let candidates = forge.template_lookups(kind);
    candidates
        .into_iter()
        .map(|(dir, lookup)| lookup.find(worktree, dir))
        .find(|found| !found.is_empty())
        .unwrap_or_default()
}

/// Forges match template names case-insensitively.
pub(crate) enum Lookup {
    File(&'static str),
    Directory(&'static str),
}

impl Lookup {
    fn find(&self, worktree: &Path, dir: &str) -> Vec<Template> {
        let base = worktree.join(dir);
        let relative = |file: &str| match dir {
            "" => file.to_owned(),
            dir => format!("{dir}/{file}"),
        };
        match self {
            Self::File(name) => entry_named(&base, name)
                .and_then(|file| template(&base.join(&file), relative(&file)))
                .into_iter()
                .collect(),
            Self::Directory(name) => {
                let Some(entry) = entry_named(&base, name) else {
                    return Vec::new();
                };
                markdown_files(&base.join(&entry))
                    .into_iter()
                    .filter_map(|file| {
                        let path = base.join(&entry).join(&file);
                        template(&path, relative(&format!("{entry}/{file}")))
                    })
                    .collect()
            }
        }
    }
}

fn entry_named(dir: &Path, name: &str) -> Option<String> {
    std::fs::read_dir(dir)
        .ok()?
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .find(|entry| entry.eq_ignore_ascii_case(name))
}

/// Issue forms in YAML have no headings to check.
fn markdown_files(dir: &Path) -> Vec<String> {
    let mut files: Vec<String> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(|file| file.ok()?.file_name().into_string().ok())
        .filter(|file| file.to_ascii_lowercase().ends_with(".md"))
        .collect();
    files.sort();
    files
}

fn template(path: &Path, relative: String) -> Option<Template> {
    let text = std::fs::read_to_string(path).ok()?;
    Some(Template {
        path: relative,
        headings: headings(without_front_matter(&text)),
    })
}

fn without_front_matter(text: &str) -> &str {
    let mut lines = text.split_inclusive('\n');
    if lines.next().map(str::trim_end) != Some("---") {
        return text;
    }
    let mut offset = text.find('\n').map_or(text.len(), |end| end + 1);
    for line in lines {
        offset += line.len();
        if line.trim_end() == "---" {
            return &text[offset..];
        }
    }
    text
}

fn headings(text: &str) -> Vec<String> {
    let mut fenced = false;
    let mut found = Vec::new();
    for line in text.lines().map(str::trim) {
        if line.starts_with("```") || line.starts_with("~~~") {
            fenced = !fenced;
            continue;
        }
        let level = line.bytes().take_while(|byte| *byte == b'#').count();
        let rest = &line[level..];
        if !fenced && (1..=6).contains(&level) && (rest.is_empty() || rest.starts_with(' ')) {
            let heading = rest.trim().trim_end_matches('#').trim();
            if !heading.is_empty() {
                found.push(heading.to_owned());
            }
        }
    }
    found
}

fn edit(item: &Item, flag: &str) -> String {
    format!("shoal {} edit {} {flag}", item.kind, item.number)
}

fn described(label: &Label) -> String {
    match label.description.as_str() {
        "" => label.name.clone(),
        description => format!("{}: {description}", label.name),
    }
}

#[cfg(test)]
mod tests;
