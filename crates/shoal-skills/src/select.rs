//! Which skills a pass installs, from the built-in skills and what each
//! source supplies, and which names clash.
use std::collections::BTreeMap;

use shoal_protocol::skills::SkillOrigin;

use crate::skill::Skill;

/// What one enabled source supplied at a pass.
pub(crate) struct Supplied {
    pub(crate) source: String,
    /// `None` while its files cannot be read, such as before its first
    /// clone or with its directory gone.
    pub(crate) skills: Option<Vec<Skill>>,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Selection {
    /// The skills to install, each name once.
    pub(crate) skills: Vec<Skill>,
    /// Where each of them comes from.
    pub(crate) origins: BTreeMap<String, SkillOrigin>,
    /// The skill names that more than one origin supplies, by name, with
    /// [`SkillOrigin::Clash`] naming them.
    pub(crate) clashes: BTreeMap<String, SkillOrigin>,
    /// Whether every source could be read. Until then a managed skill no
    /// source supplies may still belong to one, so a pass keeps it.
    pub(crate) complete: bool,
}

/// The skills to install: every built-in skill, and each source's skill
/// whose name no other source and no built-in skill has. A clash installs
/// none of the sources' skills, so no source wins by the order it is read
/// in; a `skills` list resolves it.
pub(crate) fn select(built_in: Vec<Skill>, supplied: Vec<Supplied>) -> Selection {
    let mut selection = Selection {
        complete: supplied.iter().all(|source| source.skills.is_some()),
        ..Selection::default()
    };
    let mut by_name: BTreeMap<String, Vec<(String, Skill)>> = BTreeMap::new();
    for Supplied { source, skills } in supplied {
        for skill in skills.into_iter().flatten() {
            let name = skill.name.clone();
            by_name
                .entry(name)
                .or_default()
                .push((source.clone(), skill));
        }
    }
    for skill in built_in {
        selection
            .origins
            .insert(skill.name.clone(), SkillOrigin::Shoal);
        if let Some(sources) = by_name.remove(&skill.name) {
            let clash = clash(&sources, true);
            selection.clashes.insert(skill.name.clone(), clash);
        }
        selection.skills.push(skill);
    }
    for (name, mut sources) in by_name {
        if sources.len() > 1 {
            selection.clashes.insert(name, clash(&sources, false));
            continue;
        }
        let Some((source, skill)) = sources.pop() else {
            continue;
        };
        selection
            .origins
            .insert(name, SkillOrigin::Source { source });
        selection.skills.push(skill);
    }
    selection
}

fn clash(sources: &[(String, Skill)], built_in: bool) -> SkillOrigin {
    SkillOrigin::Clash {
        sources: sources.iter().map(|(source, _)| source.clone()).collect(),
        built_in,
    }
}

#[cfg(test)]
mod tests;
