//! What a pass makes of one skill directory, from what it found there.
use std::collections::{BTreeMap, BTreeSet};

use crate::{record::Record, skill::Skill};

/// What a skill's entry in the directory holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Found {
    Missing,
    /// A real directory whose files are the wanted skill's, with no file
    /// Shoal wrote before and the skill dropped.
    Current,
    /// Anything else, such as another version, a changed copy or a link.
    Other,
}

/// The changes a pass makes to one skill directory.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Plan<'a> {
    /// Wanted skills to write as regular copies.
    pub(crate) install: Vec<&'a Skill>,
    /// Managed skills no longer wanted, to remove.
    pub(crate) retire: Vec<String>,
    /// Wanted skills that a local skill came to take the place of, which
    /// the user hears of once.
    pub(crate) shadowed: Vec<&'a str>,
    /// The record while the changes run: every skill managed before or
    /// after them, so a pass cut off midway plans them again instead of
    /// taking a half-written skill for a local one.
    pub(crate) claimed: Record,
    /// The record once the changes are made.
    pub(crate) record: Record,
}

/// The plan for a directory whose `record` lists what Shoal manages there,
/// where `found` says what each wanted or managed skill's entry holds; an
/// entry it does not name is missing. Shoal replaces what it manages
/// whatever that holds, takes a free name, and leaves every other entry,
/// a local skill, alone. Unless `complete`, `wanted` may lack skills of a
/// source that could not be read, so a managed skill it leaves out stays.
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
