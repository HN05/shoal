use std::{collections::BTreeMap, path::PathBuf, sync::Mutex};

use shoal_core::config::recovery::Diagnostic;

#[derive(Default)]
pub(super) struct Reported(Mutex<BTreeMap<Vec<PathBuf>, Vec<Diagnostic>>>);

impl Reported {
    pub(super) fn changed(
        &self,
        files: impl IntoIterator<Item = PathBuf>,
        diagnostics: &[Diagnostic],
    ) -> Vec<Diagnostic> {
        let mut files: Vec<_> = files.into_iter().collect();
        files.sort();
        files.dedup();
        let current = diagnostics.to_vec();
        let mut reported = self.0.lock().unwrap();
        let previous = reported.get(&files).map(Vec::as_slice).unwrap_or_default();
        let new = current
            .iter()
            .filter(|diagnostic| {
                !previous.iter().any(|old| {
                    old.file == diagnostic.file
                        && old.setting == diagnostic.setting
                        && old.reason == diagnostic.reason
                })
            })
            .cloned()
            .collect();
        if current.is_empty() {
            reported.remove(&files);
        } else {
            reported.insert(files, current);
        }
        new
    }
}

#[cfg(test)]
mod tests;
