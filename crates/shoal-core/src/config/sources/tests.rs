use super::*;

fn parse(text: &str) -> Sources {
    toml::from_str(text).unwrap()
}

fn checked(text: &str) -> Result<Vec<EnabledSource>> {
    enabled(&parse(text), Path::new("/home/me"))
}

fn refusal(text: &str) -> String {
    format!("{:#}", checked(text).unwrap_err())
}

#[test]
fn a_git_source_takes_the_default_branch_and_interval() {
    let sources =
        checked("[personal]\nurl = 'https://example.com/skills'\n[personal.skills]\n").unwrap();
    assert_eq!(
        sources,
        [EnabledSource {
            name: "personal".into(),
            location: Location::Git {
                url: "https://example.com/skills".into(),
                branch: None,
                fetch_every: Duration::from_secs(600),
            },
            skills: Some(SkillsKind {
                path: PathBuf::new(),
                only: None,
            }),
        }]
    );
}

#[test]
fn a_directory_source_expands_the_home() {
    let sources =
        checked("[mac]\npath = '~/mac-skills'\n[mac.skills]\npath = 'skills'\nskills = ['pdf']\n")
            .unwrap();
    assert_eq!(
        sources[0].location,
        Location::Directory("/home/me/mac-skills".into())
    );
    assert_eq!(
        sources[0].skills,
        Some(SkillsKind {
            path: "skills".into(),
            only: Some(["pdf".to_owned()].into()),
        })
    );
}

#[test]
fn a_disabled_source_is_left_out_unchecked() {
    assert_eq!(checked("[shared]\nenabled = false\n").unwrap(), []);
}

#[test]
fn a_source_without_a_kind_table_is_refused() {
    let refusal = refusal("[personal]\nurl = 'https://example.com/skills'\n");
    assert!(
        refusal.contains("[machine.sources.personal.skills]"),
        "{refusal}"
    );
}

#[test]
fn a_source_needs_exactly_one_location() {
    let both = refusal("[s]\nurl = 'https://example.com/s'\npath = '/s'\n[s.skills]\n");
    assert!(both.contains("not both"), "{both}");
    let neither = refusal("[s]\n[s.skills]\n");
    assert!(neither.contains("needs a url or a path"), "{neither}");
}

#[test]
fn a_directory_source_refuses_git_options() {
    let refusal = refusal("[s]\npath = '/s'\nbranch = 'main'\n[s.skills]\n");
    assert!(refusal.contains("only to a source with a url"), "{refusal}");
}

#[test]
fn a_relative_directory_is_refused() {
    let refusal = refusal("[s]\npath = 'skills'\n[s.skills]\n");
    assert!(refusal.contains("absolute"), "{refusal}");
}

#[test]
fn a_skills_path_must_stay_inside_the_source() {
    for path in ["../elsewhere", "/skills"] {
        let refusal = refusal(&format!("[s]\npath = '/s'\n[s.skills]\npath = '{path}'\n"));
        assert!(refusal.contains("relative to the source"), "{refusal}");
    }
}

#[test]
fn invalid_names_and_values_are_refused() {
    for text in [
        "[s]\nurl = '-u'\n[s.skills]\n",
        "[s]\nurl = 'https://example.com/s'\nbranch = 'a..b'\n[s.skills]\n",
        "[s]\nurl = 'https://example.com/s'\nfetch_minutes = 0\n[s.skills]\n",
        "[s]\npath = '/s'\n[s.skills]\nskills = ['a b']\n",
        "['a b']\npath = '/s'\n[s.skills]\n",
    ] {
        assert!(checked(text).is_err(), "accepted {text}");
    }
}

#[test]
fn a_default_source_must_name_a_source_of_skills() {
    let sources = parse("[mac]\npath = '/s'\n[mac.skills]\n[bare]\npath = '/b'\n");
    let default = |name: &str| SkillSettings {
        default_source: Some(name.into()),
    };
    assert!(default("mac").validate(&sources).is_ok());
    for name in ["bare", "other"] {
        let refusal = format!("{:#}", default(name).validate(&sources).unwrap_err());
        assert!(refusal.contains(name), "{refusal}");
    }
}
