//! The alerts that tell the user of a skill Shoal cannot install as asked,
//! or a source it cannot fetch or read.
use std::path::Path;

use shoal_daemon_base::alerts::{About, AlertKind, NewAlert};
use shoal_protocol::skills::SkillOrigin;

/// Where every alert points the user for the whole picture.
const LISTING: &str = "`shoal skill ls` shows every skill and source";

pub(crate) fn shadowed(skill: &str, origin: Option<&SkillOrigin>, directory: &Path) -> NewAlert {
    let installed = match origin {
        Some(SkillOrigin::Source { source }) => format!("the {skill} skill from source {source}"),
        _ => format!("Shoal's {skill} skill"),
    };
    alert(format!(
        "A local skill named {skill} in {} takes the place of {installed} there; remove or rename it to receive Shoal's copy. {LISTING}.",
        directory.display()
    ))
}

pub(crate) fn clash(skill: &str, clash: &SkillOrigin) -> NewAlert {
    let SkillOrigin::Clash { sources, built_in } = clash else {
        return alert(format!("The skill {skill} clashes. {LISTING}."));
    };
    let sources = sources.join(", ");
    let message = if *built_in {
        format!(
            "Source {sources} supplies a skill named {skill}, which Shoal builds in, so Shoal installs its own and not the source's; leave it out with the source's skills list. {LISTING}."
        )
    } else {
        format!(
            "Sources {sources} each supply a skill named {skill}, so Shoal installs none of them; name it in only one source's skills list. {LISTING}."
        )
    };
    alert(message)
}

pub(crate) fn fetch_failed(source: &str, error: &str) -> NewAlert {
    alert(format!(
        "Shoal could not fetch the skill source {source}, and keeps the skills it installed from it: {error}. {LISTING}."
    ))
}

pub(crate) fn read_failed(source: &str, error: &str) -> NewAlert {
    alert(format!(
        "Shoal could not read the skill source {source}, and keeps the skills it installed from it: {error}. {LISTING}."
    ))
}

fn alert(message: String) -> NewAlert {
    NewAlert::shoal(AlertKind::EnvironmentProblem, About::default(), message)
}
