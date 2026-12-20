use std::collections::BTreeMap;

use shoal_core::{ai::InstructionsFile, config::sources::EnabledSource, fsutil};
use shoal_protocol::skills::InstructionsStatus;

use super::{pass, section, supply};
use crate::{clones::Clones, reach::Reach};

/// Each source that gives instructions, by name, with the tools whose
/// files hold its section now.
pub(crate) fn statuses(
    files: BTreeMap<String, InstructionsFile>,
    sources: &[EnabledSource],
    clones: &Clones,
    lineages: &BTreeMap<String, Vec<String>>,
) -> BTreeMap<String, InstructionsStatus> {
    let supplied = supply::gather(sources, clones, lineages).supplied;
    let mut statuses: BTreeMap<String, InstructionsStatus> = (supplied.into_iter())
        .map(|source| {
            let unused = source.assembly.map(|assembly| assembly.unused);
            let status = InstructionsStatus {
                tools: Vec::new(),
                unused: unused.unwrap_or_default(),
            };
            (source.source, status)
        })
        .collect();
    for (file, tools) in pass::shared(files, &Reach::Anywhere) {
        let text = fsutil::read_optional(&file).ok().flatten();
        let Some(document) = text.and_then(|text| section::parse(&text).ok()) else {
            continue;
        };
        for source in document.sections.keys() {
            if let Some(status) = statuses.get_mut(source) {
                status.tools.extend(tools.iter().cloned());
            }
        }
    }
    for status in statuses.values_mut() {
        status.tools.sort();
    }
    statuses
}

#[cfg(test)]
mod tests;
