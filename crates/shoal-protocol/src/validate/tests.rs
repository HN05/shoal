use super::*;

#[test]
fn lowercase_letters_then_digits_have_a_selectors_shape() {
    for value in ["r12", "pr42", "ci2765", "space12", "web3"] {
        assert!(selector_shaped(value), "{value} reads as a selector");
    }
}

#[test]
fn other_names_lack_a_selectors_shape() {
    for value in [
        "shoal", "12", "r", "R12", "r12a", "r-12", "my-repo2", "2r", "",
    ] {
        assert!(!selector_shaped(value), "{value} reads as a name");
    }
}

#[test]
fn a_repository_name_refuses_a_selectors_shape() {
    assert!(repository_name("shoal").is_ok());
    assert!(repository_name("r12").is_err());
}

#[test]
fn a_repository_name_refuses_digits_alone() {
    assert!(repository_name("2048").is_err());
}
