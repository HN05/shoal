use super::*;

#[test]
fn a_set_is_shown_as_its_members_and_a_malformed_one_is_refused() {
    let set = set_of(Some("m1/s:-done")).unwrap();
    assert_eq!(
        set.map(|set| set.to_string()).as_deref(),
        Some("m1/s:-done")
    );
    let refused = set_of(Some("r12/pr:done")).unwrap_err().to_string();
    assert!(refused.contains("takes no filter `done`"), "{refused}");
    assert_eq!(set_of(Some("s3")).unwrap(), None);
    assert_eq!(set_of(Some("resource")).unwrap(), None);
    let url = "https://forge.example/team/repo/pulls/7/";
    assert_eq!(set_of(Some(url)).unwrap(), None);
}

#[test]
fn the_current_space_s_selectors_are_a_space_not_an_item() {
    for current in [".", "s.", ".."] {
        assert!(
            status_target(Some(current), None).unwrap().is_none(),
            "{current}"
        );
    }
}
