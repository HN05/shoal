use super::*;
use shoal_ids::space_ids::SpaceNumber;

fn shown(name: &SpaceName) -> Option<(Selector, &SpaceName)> {
    Some((Selector::from(SpaceNumber::new(3)), name))
}

#[test]
fn each_outcome_says_why_the_place_restores_no_agent() {
    let name = SpaceName::parse("Fix login").unwrap();
    let cases = [
        (explanation(&Outcome::NoPlace), "not a place"),
        (explanation(&Outcome::StillRunning), "earlier run"),
        (
            declined(Declined::Stopped, shown(&name)),
            "s3 Fix login is stopped",
        ),
        (declined(Declined::Stopped, None), "shoal resume"),
        (
            declined(Declined::Elsewhere, shown(&name)),
            "shoal attach s3",
        ),
        (declined(Declined::Elsewhere, None), "another place"),
        (declined(Declined::Gone, shown(&name)), "nothing of its run"),
    ];
    for (said, expected) in cases {
        assert!(said.contains(expected), "{said}");
    }
}
