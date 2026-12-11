use std::collections::{BTreeMap, BTreeSet};

use crate::{record::Record, skill::Skill};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Found {
    Missing,
    Current,
    Other,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Plan<'a> {
    pub(crate) install: Vec<&'a Skill>,
    pub(crate) retire: Vec<String>,
    pub(crate) shadowed: Vec<&'a str>,
    /// Every skill managed before or after the changes, so a pass cut off
    /// midway plans them again instead of taking a half-written skill for a
    /// local one.
    pub(crate) claimed: Record,
    pub(crate) record: Record,
}

/// Unless `complete`, `wanted` may lack skills of a source that could not
/// be read, so a managed skill it leaves out stays.
pub(crate) fn plan<'a>(
    record: &Record,
    wanted: &'a [Skill],
    found: &BTreeMap<String, Found>,
    complete: bool,
) -> Plan<'a> {
    let found = |name: &str| found.get(name).copied().unwrap_or(Found::Missing);
    let mut plan = Plan {
        install: Vec::new(),
        retire: Vec::new(),
        shadowed: Vec::new(),
        claimed: Record::default(),
        record: Record::default(),
    };
    for skill in wanted {
        let name = skill.name.as_str();
        let found = found(name);
        if record.managed.contains(name) || found == Found::Missing {
            plan.record.managed.insert(name.to_owned());
            let files = skill.extra_files();
            if !files.is_empty() {
                plan.record.files.insert(name.to_owned(), files);
            }
            if found != Found::Current {
                plan.install.push(skill);
            }
        } else {
            plan.record.shadowed.insert(name.to_owned());
            if !record.shadowed.contains(name) {
                plan.shadowed.push(name);
            }
        }
    }
    let wanted = |name: &String| wanted.iter().any(|skill| skill.name == *name);
    for name in record.managed.iter().filter(|name| !wanted(name)) {
        if complete {
            plan.retire.push(name.clone());
        } else {
            plan.record.managed.insert(name.clone());
            if let Some(files) = record.files.get(name) {
                plan.record.files.insert(name.clone(), files.clone());
            }
        }
    }
    let managed: BTreeSet<String> = (record.managed.iter())
        .chain(&plan.record.managed)
        .cloned()
        .collect();
    let files = |name: &String| -> BTreeSet<String> {
        [&record.files, &plan.record.files]
            .into_iter()
            .filter_map(|files| files.get(name))
            .flatten()
            .cloned()
            .collect()
    };
    plan.claimed = Record {
        files: (managed.iter())
            .map(|name| (name.clone(), files(name)))
            .filter(|(_, files)| !files.is_empty())
            .collect(),
        managed,
        shadowed: plan.record.shadowed.clone(),
    };
    plan
}

#[cfg(test)]
mod tests;
