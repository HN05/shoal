use std::collections::BTreeMap;

use shoal_protocol::skills::SkillOrigin;

use crate::skill::Skill;

pub(crate) struct Supplied {
    pub(crate) source: String,
    pub(crate) skills: Option<Vec<Skill>>,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Selection {
    pub(crate) skills: Vec<Skill>,
    pub(crate) origins: BTreeMap<String, SkillOrigin>,
    pub(crate) clashes: BTreeMap<String, SkillOrigin>,
    /// Until every source could be read, a managed skill no source supplies
    /// may still belong to one, so a pass keeps it.
    pub(crate) complete: bool,
}

/// A clash installs none of the sources' skills, so no source wins by the
/// order it is read in; a `skills` list resolves it.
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
