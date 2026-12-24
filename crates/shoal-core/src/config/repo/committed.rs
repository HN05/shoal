//! What a commit of the repository config sets for every machine, over the
//! built-in defaults alone, as the merge queue reads it from the default
//! branch.
use crate::config::options::{self, Options};
use anyhow::{Result, bail};
use std::path::Path;

use crate::config::recovery::{Source, recover};

use super::{ConflictsConfig, Merge, MergeConfig};

/// The sections the queue reads, so that every machine drives it alike.
#[derive(Debug, Clone)]
pub struct Committed {
    pub merge: Merge,
    /// The `[conflicts] sensitive` globs, whose files a batch must not
    /// change on both sides.
    pub sensitive: Vec<String>,
}

/// The `[merge]` and `[conflicts]` options of the repository config `text`
/// in `file`. A rejected setting outside them is skipped, as runtime readers
/// skip it. One inside, or a file that is no TOML, refuses: the queue would
/// read as off, or skip its check of sensitive files, where the file may
/// set them.
pub fn committed(file: &Path, text: &str) -> Result<Committed> {
    let mut diagnostics = Vec::new();
    let mut sources = [Source::new(
        file.to_owned(),
        text.to_owned(),
        &mut diagnostics,
    )];
    let parsed = recover(&mut sources, &mut diagnostics, |sources| {
        sources[0].parse(super::parse)
    })?;
    if let Some(rejected) = (diagnostics.iter()).find(|found| concerns_queue(&found.setting)) {
        bail!("{}", rejected.report());
    }
    let mut merge = MergeConfig::built_in();
    merge.merge(parsed.merge, options::Merge::SameLevel);
    let mut conflicts = ConflictsConfig::built_in();
    conflicts.merge(parsed.conflicts, options::Merge::SameLevel);
    Ok(Committed {
        merge: merge.resolve("merge")?,
        sensitive: conflicts.resolve("conflicts")?.sensitive,
    })
}

/// A diagnostic without a setting rejects the whole file.
fn concerns_queue(setting: &[String]) -> bool {
    setting
        .first()
        .is_none_or(|table| table == "merge" || table == "conflicts")
}

#[cfg(test)]
mod tests;
