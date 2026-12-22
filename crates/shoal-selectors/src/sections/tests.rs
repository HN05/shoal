use super::*;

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
