//! What a pass makes of one skill directory, from what it found there.
use std::collections::BTreeMap;

use shoal_core::skills::Skill;

use crate::record::Record;

/// What a skill's entry in the directory holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Found {
    Missing,
    /// A real directory whose `SKILL.md` is the built-in skill's.
    Current,
    /// Anything else, such as another version, a changed copy or a link.
    Other,
}

/// The changes a pass makes to one skill directory.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Plan<'a> {
    /// Built-in skills to write as regular copies.
    pub(crate) install: Vec<&'a Skill>,
    /// Managed skills Shoal no longer builds in, to remove.
    pub(crate) retire: Vec<String>,
    /// Built-in skills that a local skill came to take the place of, which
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
/// where `found` says what each built-in or managed skill's entry holds; an
/// entry it does not name is missing. Shoal replaces what it manages
/// whatever that holds, takes a free name, and leaves every other entry,
/// a local skill, alone.
pub(crate) fn plan<'a>(
    record: &Record,
    built_in: &'a [Skill],
    found: &BTreeMap<String, Found>,
) -> Plan<'a> {
    let found = |name: &str| found.get(name).copied().unwrap_or(Found::Missing);
    let mut plan = Plan {
        install: Vec::new(),
        retire: Vec::new(),
        shadowed: Vec::new(),
        claimed: Record::default(),
        record: Record::default(),
    };
    for skill in built_in {
        let name = skill.name;
        let found = found(name);
        if record.managed.contains(name) || found == Found::Missing {
            plan.record.managed.insert(name.to_owned());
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
    let built_in = |name: &String| built_in.iter().any(|skill| skill.name == name);
    plan.retire = (record.managed.iter())
        .filter(|name| !built_in(name))
        .cloned()
        .collect();
    plan.claimed = Record {
        managed: (record.managed.iter())
            .chain(&plan.record.managed)
            .cloned()
            .collect(),
        shadowed: plan.record.shadowed.clone(),
    };
    plan
}

#[cfg(test)]
mod tests;
