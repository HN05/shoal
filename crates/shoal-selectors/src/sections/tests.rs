use super::*;

fn shown(text: &str) -> Shown {
    Shown::parse(text).unwrap()
}

fn refused(text: &str) -> String {
    Shown::parse(text).unwrap_err().to_string()
}

#[test]
fn a_section_word_ends_a_view_of_its_entity() {
    let progress = shown("s12/progress");
    assert_eq!(progress.entity, Viewed::One("s12".parse().unwrap()));
    assert_eq!(progress.section, Some(Section::Progress));
    assert_eq!(shown("r12/pr42/diff").to_string(), "r12/pr42/diff");
    assert_eq!(shown("./log").entity, Viewed::Current(Current::Innermost));
}

#[test]
fn an_entity_alone_shows_its_overview() {
    for text in ["s12", "r12/pr42", "s3/t2", "."] {
        assert_eq!(shown(text).section, None, "{text}");
        assert_eq!(shown(text).to_string(), text);
    }
}

#[test]
fn a_section_its_kind_does_not_hold_is_refused_naming_those_it_does() {
    let message = refused("pr42/progress");
    assert!(
        message.contains("a PR holds no section `progress`"),
        "{message}"
    );
    assert!(message.contains("diff or commits"), "{message}");
    let message = refused("i42/log");
    assert!(message.contains("an issue holds no sections"), "{message}");
}

#[test]
fn a_word_that_names_no_section_is_refused() {
    let message = refused("s12/progres");
    assert!(message.contains("`progres` is no section"), "{message}");
}

#[test]
fn every_section_word_reads_back_and_belongs_to_some_kind() {
    for section in Section::ALL {
        assert_eq!(Section::of_word(section.word()), Some(section));
        let held = Kind::ALL
            .iter()
            .any(|kind| Section::of(*kind).contains(&section));
        assert!(held, "{section}");
        assert!(Kind::of_prefix(section.word()).is_none(), "{section}");
    }
}
