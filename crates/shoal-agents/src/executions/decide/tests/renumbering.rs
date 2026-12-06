use super::*;
use proptest::prelude::*;
use shoal_ids::space_ids::SpaceNumber;

fn number(n: u32) -> SpaceNumber {
    SpaceNumber::new(n)
}

/// A control the wrapper prints a line after, followed by a step that
/// sends none.
fn answer() -> Vec<Step> {
    vec![Step::Log("saved".into()), Step::Send(Control::CommandKept)]
}

#[test]
fn a_renumbered_space_goes_out_before_the_next_control() {
    let known = Numbering::Known(number(3));
    let (after, steps) = known.tell(Some(number(5)), answer());
    assert_eq!(after, Numbering::Known(number(5)));
    assert!(
        matches!(
            &steps[..],
            [
                Step::Log(_),
                Step::Send(Control::Renumbered { number: told }),
                Step::Send(Control::CommandKept),
            ] if *told == number(5)
        ),
        "{steps:?}"
    );
}

#[test]
fn a_wrapper_that_reads_no_renumbering_hears_none() {
    let (after, steps) = Numbering::Unheard.tell(Some(number(5)), answer());
    assert_eq!(after, Numbering::Unheard);
    assert_eq!(steps.len(), 2, "{steps:?}");
}

/// A step for each of `sends`, which sends a control where it is true.
fn steps_of(sends: &[bool]) -> Vec<Step> {
    (sends.iter())
        .map(|sends| match sends {
            true => Step::Send(Control::CommandKept),
            false => Step::Log("quiet".into()),
        })
        .collect()
}

fn numbers() -> impl Strategy<Value = SpaceNumber> {
    (1..4u32).prop_map(SpaceNumber::new)
}

proptest::proptest! {
    #![proptest_config(shoal_core::test_support::properties::config())]

    /// Every control the wrapper receives follows the space's current
    /// number, which it hears at most once, and the steps keep their order.
    #[test]
    fn every_control_follows_the_current_number(
        known in numbers(),
        current in proptest::option::of(numbers()),
        sends in proptest::collection::vec(any::<bool>(), 0..5),
    ) {
        let given = steps_of(&sends);
        let (after, steps) = Numbering::Known(known).tell(current, steps_of(&sends));
        let renumbered: Vec<usize> = (steps.iter().enumerate())
            .filter(|(_, step)| matches!(step, Step::Send(Control::Renumbered { .. })))
            .map(|(at, _)| at)
            .collect();
        let told = sends.contains(&true) && current.is_some_and(|current| current != known);
        prop_assert_eq!(renumbered.len(), usize::from(told));
        let first = steps.iter().position(|step| {
            step.sends_control() && !matches!(step, Step::Send(Control::Renumbered { .. }))
        });
        if let Some(at) = renumbered.first() {
            prop_assert_eq!(Some(at + 1), first);
        }
        let expected = match (told, current) {
            (true, Some(current)) => current,
            _ => known,
        };
        prop_assert_eq!(after, Numbering::Known(expected));
        let kept: Vec<String> = (steps.iter())
            .filter(|step| !matches!(step, Step::Send(Control::Renumbered { .. })))
            .map(|step| format!("{step:?}"))
            .collect();
        let given: Vec<String> = given.iter().map(|step| format!("{step:?}")).collect();
        prop_assert_eq!(kept, given);
    }
}
