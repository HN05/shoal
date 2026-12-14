use anyhow::Result;
use serde::{Deserialize, Serialize};
use shoal_refs::BranchName;

use shoal_forge_types::items::action::same_user;
use shoal_forge_types::items::{dependency::Dependency, item::Current, reference::ItemRef};

const DEPENDENCIES: &str = "dependencies";

/// Labels, assignees and blocking items are sorted, so a forge listing them
/// in another order changes nothing.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ItemDetails {
    pub(crate) title: String,
    pub(crate) body: String,
    pub(crate) labels: Vec<String>,
    pub(crate) assignees: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) milestone: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) draft: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) base: Option<BranchName>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) blocked_by: Option<Vec<String>>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Edited {
    pub(crate) before: ItemDetails,
    pub(crate) after: ItemDetails,
}

impl ItemDetails {
    pub(crate) fn of(current: &Current) -> Self {
        let item = &current.item;
        Self {
            title: item.title.clone(),
            body: current.body.clone(),
            labels: sorted(&item.labels),
            assignees: sorted(&item.assignees),
            milestone: item.milestone.clone(),
            draft: item.pr.as_ref().map(|pr| pr.draft),
            base: item.pr.as_ref().map(|pr| pr.base.clone()),
            blocked_by: None,
        }
    }

    pub(crate) fn matches_listing(&self, listed: &Self) -> bool {
        self.title == listed.title
            && self.body == listed.body
            && self.labels == listed.labels
            && self.assignees == listed.assignees
            && self.milestone == listed.milestone
            && (listed.base.is_none() || self.base == listed.base)
            && (listed.draft.is_none() || self.draft == listed.draft)
    }

    pub(crate) fn summary(&self, next: &Self) -> Option<String> {
        let mut edits = Vec::new();
        if next.title != self.title {
            edits.push(format!("title changed to \"{}\"", next.title));
        }
        if next.body != self.body {
            edits.push("description edited".into());
        }
        edits.extend(set_changes("labels", &self.labels, &next.labels));
        edits.extend(set_changes("assignees", &self.assignees, &next.assignees));
        if next.milestone != self.milestone {
            edits.push(match &next.milestone {
                Some(milestone) => format!("milestone set to {milestone}"),
                None => "milestone removed".into(),
            });
        }
        if let (Some(was), Some(draft)) = (self.draft, next.draft)
            && was != draft
        {
            edits.push(
                if draft {
                    "marked as draft"
                } else {
                    "marked ready for review"
                }
                .into(),
            );
        }
        if let (Some(was), Some(base)) = (&self.base, &next.base)
            && was != base
        {
            edits.push(format!("base branch changed to {base}"));
        }
        if let (Some(was), Some(blocked_by)) = (&self.blocked_by, &next.blocked_by) {
            edits.extend(dependency_changes(was, blocked_by));
        }
        let mut summary = edits.join("; ");
        let first = summary.chars().next()?;
        summary.replace_range(..first.len_utf8(), &first.to_uppercase().to_string());
        Some(summary)
    }

    pub(crate) fn draft_changed(&self, next: &Self) -> bool {
        matches!((self.draft, next.draft), (Some(was), Some(is)) if was != is)
    }

    pub(crate) fn assignee_removed(&self, next: &Self) -> bool {
        (self.assignees.iter())
            .any(|was| !(next.assignees.iter()).any(|assignee| same_user(assignee, was)))
    }

    /// Takes only the names the action added to or removed from a list, so a
    /// name someone else changed since the cursor last saw the item is still
    /// reported.
    fn adopt(&mut self, edited: &Edited) {
        let Edited { before, after } = edited;
        adopt(&mut self.title, &before.title, &after.title);
        adopt(&mut self.body, &before.body, &after.body);
        adopt_names(&mut self.labels, &before.labels, &after.labels);
        adopt_names(&mut self.assignees, &before.assignees, &after.assignees);
        adopt(&mut self.milestone, &before.milestone, &after.milestone);
        adopt(&mut self.draft, &before.draft, &after.draft);
        adopt(&mut self.base, &before.base, &after.base);
        if let (Some(seen), Some(before), Some(after)) =
            (&mut self.blocked_by, &before.blocked_by, &after.blocked_by)
        {
            adopt_items(seen, before, after);
        }
    }
}

impl Edited {
    pub fn retarget(from: &BranchName, to: &BranchName) -> Self {
        let base = |branch: &BranchName| ItemDetails {
            base: Some(branch.clone()),
            ..ItemDetails::default()
        };
        Self {
            before: base(from),
            after: base(to),
        }
    }

    pub fn dependency(blocker: &str, added: bool) -> Self {
        let blocked_by = |blocking: bool| ItemDetails {
            blocked_by: Some(blocking.then(|| blocker.to_owned()).into_iter().collect()),
            ..ItemDetails::default()
        };
        Self {
            before: blocked_by(!added),
            after: blocked_by(added),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.before == self.after
    }

    pub fn changed_draft(&self) -> bool {
        self.before.draft_changed(&self.after)
    }
}

impl super::Snapshot {
    pub(crate) fn adopt_edited(&mut self, edited: &Edited) {
        if let Some(details) = &mut self.details {
            details.adopt(edited);
        }
    }

    pub fn issue_dependencies(&self) -> Option<(&str, &[String])> {
        let details = self.details.as_ref()?;
        Some((
            &details.body,
            details.blocked_by.as_deref().unwrap_or_default(),
        ))
    }

    pub(crate) fn record_blocked_by(&mut self, dependencies: Result<Vec<Dependency>>) {
        match dependencies {
            Ok(dependencies) => {
                if let Some(details) = &mut self.details {
                    details.blocked_by = Some(blocker_urls(&dependencies));
                }
            }
            Err(error) => self.record_error(DEPENDENCIES, error),
        }
    }

    /// Keeps what `previous` saw, so a failed read reports no dependency as
    /// removed.
    pub(crate) fn retain_failed_dependencies(&mut self, previous: &Self) {
        if !self.errors.contains_key(DEPENDENCIES) {
            return;
        }
        if let (Some(details), Some(seen)) = (&mut self.details, &previous.details) {
            details.blocked_by.clone_from(&seen.blocked_by);
        }
    }

    /// A poll may have read the item before an own action changed it.
    pub(crate) fn adopt_details(&mut self, previous: &Self) {
        if previous.details.is_some() {
            self.details.clone_from(&previous.details);
        }
    }
}

fn adopt<T: Clone + PartialEq>(seen: &mut T, before: &T, after: &T) {
    if before != after {
        seen.clone_from(after);
    }
}

fn adopt_names(seen: &mut Vec<String>, before: &[String], after: &[String]) {
    seen.retain(|name| after.contains(name) || !before.contains(name));
    for name in after {
        if !before.contains(name) && !seen.contains(name) {
            seen.push(name.clone());
        }
    }
    seen.sort();
}

fn adopt_items(seen: &mut Vec<String>, before: &[String], after: &[String]) {
    let keys = |urls: &[String]| {
        urls.iter()
            .map(|url| item_identity(url))
            .collect::<Vec<_>>()
    };
    let (was, is) = (keys(before), keys(after));
    seen.retain(|url| {
        let key = item_identity(url);
        is.contains(&key) || !was.contains(&key)
    });
    for (url, key) in after.iter().zip(&is) {
        let known = seen.iter().any(|seen| item_identity(seen) == *key);
        if !was.contains(key) && !known {
            seen.push(url.clone());
        }
    }
    seen.sort();
}

fn blocker_urls(dependencies: &[Dependency]) -> Vec<String> {
    let mut urls: Vec<_> = (dependencies.iter())
        .map(|dependency| dependency.blocker.url().to_owned())
        .collect();
    urls.sort();
    urls
}

fn sorted(names: &[String]) -> Vec<String> {
    let mut names = names.to_vec();
    names.sort();
    names
}

fn set_changes(noun: &str, previous: &[String], next: &[String]) -> Vec<String> {
    let leads = (format!("{noun} added:"), format!("{noun} removed:"));
    described_changes(previous, next, (&leads.0, &leads.1), str::to_owned)
}

/// Items compare by identity, so a URL another scheme or letter case names
/// is no change.
fn dependency_changes(previous: &[String], next: &[String]) -> Vec<String> {
    let leads = ("now blocked by", "no longer blocked by");
    described_changes(previous, next, leads, item_identity)
}

fn item_identity(url: &str) -> String {
    url.parse::<ItemRef>()
        .map_or_else(|_| url.to_owned(), |item| item.identity())
}

fn described_changes(
    previous: &[String],
    next: &[String],
    (added, removed): (&str, &str),
    key: fn(&str) -> String,
) -> Vec<String> {
    let missing = |from: &[String], set: &[String]| {
        let keys: Vec<String> = set.iter().map(|name| key(name)).collect();
        from.iter()
            .filter(|name| !keys.contains(&key(name)))
            .cloned()
            .collect::<Vec<_>>()
    };
    [
        (added, missing(next, previous)),
        (removed, missing(previous, next)),
    ]
    .into_iter()
    .filter(|(_, names)| !names.is_empty())
    .map(|(lead, names)| format!("{lead} {}", names.join(", ")))
    .collect()
}
