use crate::config::options::{self, Options};
use shoal_forge_types::items::action::MergeMethod;

use anyhow::{Result, bail};
use std::path::Path;

use crate::config::recovery::{Source, recover};
use serde::{Deserialize, Serialize};

#[derive(Debug, Default, Clone, Serialize, Deserialize, Options)]
#[serde(default, deny_unknown_fields)]
#[options(resolved = Merge)]
pub struct MergeConfig {
    #[option(default = true)]
    pub enabled: Option<bool>,
    #[option(default = true)]
    pub confirm: Option<bool>,
    #[option(default = false)]
    pub push: Option<bool>,
    pub method: Option<MergeMethod>,
    #[option(section)]
    pub queue: MergeQueueConfig,
}

#[derive(Debug, Default, Clone, Serialize, Deserialize, Options)]
#[serde(default, deny_unknown_fields)]
#[options(resolved = MergeQueue)]
pub struct MergeQueueConfig {
    #[option(default = false)]
    pub enabled: Option<bool>,
    #[option(default = "merge".to_owned())]
    pub label: Option<String>,
    #[option(default = 5)]
    pub batch_size: Option<usize>,
    /// The commit status contexts a batch waits for.
    #[option(default = Vec::new())]
    pub checks: Option<Vec<String>>,
}

/// The `[merge]` options of the repository config `text` in `file` over the
/// built-in defaults alone, as a commit of that file sets them for every
/// machine. A rejected setting outside `[merge]` is skipped, as runtime
/// readers skip it. One inside, or a file that is no TOML, refuses: the
/// queue would read as off where the file may turn it on.
pub fn committed_merge(file: &Path, text: &str) -> Result<Merge> {
    let mut diagnostics = Vec::new();
    let mut sources = [Source::new(
        file.to_owned(),
        text.to_owned(),
        &mut diagnostics,
    )];
    let parsed = recover(&mut sources, &mut diagnostics, |sources| {
        sources[0].parse(super::parse)
    })?;
    if let Some(rejected) = (diagnostics.iter()).find(|found| concerns_merge(&found.setting)) {
        bail!("{}", rejected.report());
    }
    let mut merge = MergeConfig::built_in();
    merge.merge(parsed.merge, options::Merge::SameLevel);
    merge.resolve("merge")
}

/// A diagnostic without a setting rejects the whole file.
fn concerns_merge(setting: &[String]) -> bool {
    setting.first().is_none_or(|table| table == "merge")
}

impl MergeConfig {
    pub(crate) fn validate(&self) -> Result<()> {
        self.queue.validate()?;
        let replays = matches!(self.method, Some(MergeMethod::Rebase | MergeMethod::Squash));
        crate::config_error::ensure_combination(
            &[&["merge", "queue", "enabled"], &["merge", "method"]],
            self.queue.enabled != Some(true) || replays,
            format_args!(
                "merge.queue.enabled needs merge.method \"rebase\" or \"squash\", by which \
                 the queue replays each PR onto the default branch"
            ),
        )
    }
}

impl MergeQueueConfig {
    fn validate(&self) -> Result<()> {
        if let Some(label) = &self.label {
            crate::config_error::ensure(
                "merge.queue.label",
                !label.trim().is_empty(),
                format_args!("merge.queue.label must name a label"),
            )?;
        }
        if let Some(size) = self.batch_size {
            crate::config_error::ensure(
                "merge.queue.batch_size",
                (1..=100).contains(&size),
                format_args!("merge.queue.batch_size must be between 1 and 100"),
            )?;
        }
        for check in self.checks.iter().flatten() {
            crate::config_error::ensure(
                "merge.queue.checks",
                !check.trim().is_empty(),
                format_args!("merge.queue.checks must name commit status contexts"),
            )?;
        }
        let checks = self.checks.as_deref().unwrap_or_default();
        crate::config_error::ensure_combination(
            &[
                &["merge", "queue", "enabled"],
                &["merge", "queue", "checks"],
            ],
            self.enabled != Some(true) || !checks.is_empty(),
            format_args!(
                "merge.queue.enabled needs merge.queue.checks, the commit status contexts \
                 a batch waits for, such as \"ci / test (push)\""
            ),
        )
    }
}

#[cfg(test)]
mod tests;
