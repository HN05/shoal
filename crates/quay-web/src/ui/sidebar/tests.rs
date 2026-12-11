use super::monogram;

#[test]
fn a_monogram_takes_a_letter_of_each_of_the_first_two_words() {
    assert_eq!(monogram("harbor-api"), "HA");
    assert_eq!(monogram("field notes app"), "FN");
}

#[test]
fn a_monogram_of_one_word_takes_its_first_two_letters() {
    assert_eq!(monogram("harbor"), "HA");
    assert_eq!(monogram("q"), "Q");
    assert_eq!(monogram(""), "");
}
