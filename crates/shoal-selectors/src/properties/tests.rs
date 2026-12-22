use super::*;
use crate::Section;

#[test]
fn a_property_word_names_no_section_and_no_kind() {
    for property in Property::ALL {
        let first = property.words()[0];
        assert_eq!(Section::of_word(first), None, "{property}");
        assert_eq!(Kind::of_prefix(first), None, "{property}");
    }
}

#[test]
fn a_group_selects_each_property_below_it() {
    assert_eq!(Property::under(&["memory"]), [Property::MemoryFree]);
    assert_eq!(Property::under(&["memory", "free"]), [Property::MemoryFree]);
    assert_eq!(Property::under(&["free"]), []);
}
