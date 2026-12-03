use super::*;

fn skill(name: &str) -> Skill {
    let file = crate::skill::File {
        contents: name.as_bytes().to_vec(),
        executable: false,
    };
    Skill {
        name: name.to_owned(),
        files: BTreeMap::from([("SKILL.md".to_owned(), file)]),
    }
}

fn supplied(source: &str, names: Option<&[&str]>) -> Supplied {
    Supplied {
        source: source.to_owned(),
        skills: names.map(|names| names.iter().map(|name| skill(name)).collect()),
    }
}

fn names(selection: &Selection) -> Vec<&str> {
    let names = selection.skills.iter().map(|skill| skill.name.as_str());
    names.collect()
}

#[test]
fn every_source_skill_installs_beside_the_built_in_ones() {
    let selection = select(
        vec![skill("shoal")],
        vec![
            supplied("team", Some(&["pdf"])),
            supplied("mine", Some(&["notes"])),
        ],
    );
    assert_eq!(names(&selection), ["shoal", "notes", "pdf"]);
    assert_eq!(
        selection.origins["pdf"],
        SkillOrigin::Source {
            source: "team".into()
        }
    );
    assert_eq!(selection.origins["shoal"], SkillOrigin::Shoal);
    assert!(selection.clashes.is_empty() && selection.complete);
}

#[test]
fn two_sources_with_one_name_install_neither() {
    let selection = select(
        Vec::new(),
        vec![
            supplied("team", Some(&["pdf", "xlsx"])),
            supplied("mine", Some(&["pdf"])),
        ],
    );
    assert_eq!(names(&selection), ["xlsx"]);
    assert_eq!(
        selection.clashes["pdf"],
        SkillOrigin::Clash {
            sources: vec!["team".into(), "mine".into()],
            built_in: false,
        }
    );
}

#[test]
fn a_source_never_replaces_a_built_in_skill() {
    let selection = select(
        vec![skill("shoal")],
        vec![supplied("team", Some(&["shoal"]))],
    );
    assert_eq!(names(&selection), ["shoal"]);
    assert_eq!(selection.skills[0], skill("shoal"));
    assert_eq!(
        selection.clashes["shoal"],
        SkillOrigin::Clash {
            sources: vec!["team".into()],
            built_in: true,
        }
    );
}

#[test]
fn a_source_that_cannot_be_read_leaves_the_selection_incomplete() {
    let selection = select(
        Vec::new(),
        vec![supplied("team", None), supplied("mine", Some(&["notes"]))],
    );
    assert_eq!(names(&selection), ["notes"]);
    assert!(!selection.complete);
}
