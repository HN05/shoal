use std::{collections::BTreeMap, path::PathBuf, sync::Mutex};

use shoal_core::config::recovery::Diagnostic;

#[derive(Default)]
pub(super) struct Reported(Mutex<Reports>);

#[derive(Default)]
struct Reports {
    contexts: BTreeMap<Vec<PathBuf>, Vec<Diagnostic>>,
    files: BTreeMap<PathBuf, Vec<Diagnostic>>,
}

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
        let previous = reported
            .contexts
            .get(&files)
            .map(Vec::as_slice)
            .unwrap_or_default();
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
            reported.contexts.remove(&files);
        } else {
            reported.contexts.insert(files, current);
        }
        new
    }

    pub(super) fn changed_files(
        &self,
        directories: impl IntoIterator<Item = PathBuf>,
        diagnostics: &[Diagnostic],
    ) -> Vec<Diagnostic> {
        let directories: Vec<_> = directories.into_iter().collect();
        let mut reported = self.0.lock().unwrap();
        let new = diagnostics
            .iter()
            .filter(|diagnostic| {
                !reported
                    .files
                    .get(&diagnostic.file)
                    .is_some_and(|previous| {
                        previous.iter().any(|old| {
                            old.setting == diagnostic.setting && old.reason == diagnostic.reason
                        })
                    })
            })
            .cloned()
            .collect();
        reported.files.retain(|file, _| {
            !directories
                .iter()
                .any(|directory| file.starts_with(directory))
        });
        for diagnostic in diagnostics {
            reported
                .files
                .entry(diagnostic.file.clone())
                .or_default()
                .push(diagnostic.clone());
        }
        new
    }
}

#[cfg(test)]
mod tests;
