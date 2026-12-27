use super::*;

#[test]
fn every_section_word_reads_back_and_belongs_to_some_kind() {
    for section in Section::ALL {
        assert_eq!(Section::of_word(section.word()), Some(section));
        let held = Kind::ALL.iter().any(|kind| section.held_by(*kind));
        assert!(held, "{section}");
        assert!(Kind::of_prefix(section.word()).is_none(), "{section}");
    }
}

#[test]
fn an_overview_lists_leases_once_and_a_path_names_each_kind_of_them() {
    for kind in [Kind::Space, Kind::Machine] {
        assert!(!Section::of(kind).contains(&Section::Ports), "{kind}");
        assert!(Section::Ports.held_by(kind), "{kind}");
    }
    assert!(!Section::Ports.held_by(Kind::Pr));
}
