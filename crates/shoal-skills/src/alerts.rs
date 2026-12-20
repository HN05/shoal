use std::path::Path;

use shoal_daemon_base::alerts::{About, AlertKind, NewAlert};
use shoal_protocol::skills::SkillOrigin;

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

pub(crate) fn instructions_unread(source: &str, error: &str) -> NewAlert {
    alert(format!(
        "Shoal could not read the instructions of source {source}, and keeps the sections it wrote from it: {error}. {LISTING}."
    ))
}

pub(crate) fn cycle(source: &str, files: &[String]) -> String {
    let files: Vec<String> = files.iter().map(|file| format!("{file}.md")).collect();
    format!(
        "The instruction files of source {source} include each other in a cycle, {}, so Shoal keeps the sections it last wrote for the tools that read them; remove one of the includes.",
        files.join(" → ")
    )
}

pub(crate) fn conflict(conflict: &crate::instructions::Conflict) -> String {
    format!(
        "{} is the instruction file of {}, which source {} gives different instructions, so Shoal writes only its all.md there; give the tools files of their own with instructions_file.",
        conflict.file.display(),
        conflict.tools.join(", "),
        conflict.source
    )
}

pub(crate) fn unwritten(file: &Path, error: &str) -> String {
    format!(
        "Shoal could not write the user instructions in {}: {error}.",
        file.display()
    )
}

pub(crate) fn instructions_problem(message: String) -> NewAlert {
    alert(format!("{message} {LISTING}."))
}

fn alert(message: String) -> NewAlert {
    NewAlert::shoal(AlertKind::EnvironmentProblem, About::default(), message)
}
