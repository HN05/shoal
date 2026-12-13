use super::*;

#[test]
fn only_positions_that_take_prs_accept_the_current_pr() {
    assert_eq!(pull_input("pr."), Ok(ItemArg::CurrentPr));
    assert_eq!(item_input("pr."), Ok(ItemArg::CurrentPr));
    assert!(issue_arg("pr.").is_err());
    assert!(run_input("pr.").is_err());
    for other in [".", "s.", "i.", "r.", "m."] {
        assert!(pull_input(other).is_err(), "{other}");
        assert!(item_input(other).is_err(), "{other}");
    }
}
