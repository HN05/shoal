use super::*;

#[test]
fn a_list_shows_a_visible_space_either_way() {
    assert!(HiddenSpaces::Left.shows(false));
    assert!(HiddenSpaces::Shown.shows(false));
}

#[test]
fn only_a_list_of_hidden_spaces_shows_a_hidden_one() {
    assert!(!HiddenSpaces::Left.shows(true));
    assert!(HiddenSpaces::Shown.shows(true));
}
