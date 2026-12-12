use super::*;

#[test]
fn a_set_or_an_entity_of_another_kind_than_a_space_is_shown_as_lines() {
    let shown = |text| lines_of(Some(text)).unwrap().map(|query| query.to_string());
    assert_eq!(shown("m1/s:-done").as_deref(), Some("m1/s:-done"));
    assert_eq!(shown("pr12").as_deref(), Some("pr12"));
    for space in [
        "s3",
        "3",
        ".",
        "resource",
        "https://forge.example/team/repo/pulls/7/",
    ] {
        assert_eq!(shown(space), None, "{space}");
    }
    let refused = lines_of(Some("r12/pr:done")).unwrap_err().to_string();
    assert!(refused.contains("takes no filter `done`"), "{refused}");
}

#[test]
fn an_item_s_url_finds_the_spaces_that_link_it() {
    let url = "https://forge.example/team/repo/pulls/7";
    let target = status_target(Some(url), None).unwrap();
    assert!(
        matches!(target, Some(SpaceTarget::Item { .. })),
        "{target:?}"
    );
    for current in [".", "s.", "..", "s3"] {
        assert!(
            status_target(Some(current), None).unwrap().is_none(),
            "{current}"
        );
    }
}
