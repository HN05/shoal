use super::{Placement, Ties};

#[test]
fn only_a_run_nothing_ties_to_its_caller_is_handed_to_a_runner() {
    assert_eq!(Placement::of(Ties::default()), Placement::Handed);
    let none = Ties::default();
    for ties in [
        Ties {
            attached: true,
            ..none
        },
        Ties {
            input: true,
            ..none
        },
        Ties {
            nested: true,
            ..none
        },
        Ties {
            non_unicode: true,
            ..none
        },
    ] {
        assert_eq!(Placement::of(ties), Placement::Attached, "{ties:?}");
    }
}
