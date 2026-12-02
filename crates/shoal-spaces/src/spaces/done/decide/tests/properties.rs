//! Rules the completion decisions keep for every input. Each rule takes the
//! decision it checks, so a test can show that a broken one fails it.
use anyhow::Result;
use proptest::{
    collection::vec,
    option,
    prelude::*,
    test_runner::{Config, TestCaseResult, TestError, TestRunner},
};
use shoal_core::test_support::properties::config;
use shoal_protocol::{
    item_numbers::ItemNumber,
    test_support::generators::{completion, item_number},
};
use shoal_refs::test_support::commit;

use super::{
    super::{Recorded, Request, done, integrated, undone},
    space, written,
};
use crate::{
    follow_ups::FollowUps,
    model::{Completion, Space},
};

type Done = fn(&Space, &Completion, Recorded, Request) -> Result<FollowUps>;

/// What `shoal done` meets: the completion, what recording it changed, and
/// what it asks for besides.
fn repeats() -> impl Strategy<Value = (Completion, Recorded, Request)> {
    let recorded = (any::<bool>(), any::<bool>(), vec(item_number(), 0..3)).prop_map(
        |(replaced, progressed, closed)| Recorded {
            replaced,
            progressed,
            closed,
            follow_ups: written(),
        },
    );
    let request = (any::<bool>(), any::<bool>()).prop_map(|(keep_demos, runs_hook)| Request {
        keep_demos,
        runs_hook,
    });
    (completion(), recorded, request)
}

/// A `done` over the state an earlier one recorded finds nothing changed,
/// and must refuse: the refusal rolls its transaction back, so it changes
/// nothing. Only a rerun hook lets such a repeat through.
fn done_refuses_only_what_changes_nothing(
    done: Done,
    (completion, recorded, request): (Completion, Recorded, Request),
) -> TestCaseResult {
    let changed = recorded.replaced || recorded.progressed || !recorded.closed.is_empty();
    let decided = done(&space(), &completion, recorded, request);
    prop_assert_eq!(
        decided.is_ok(),
        changed || request.runs_hook,
        "{:?}",
        decided
    );
    Ok(())
}

proptest! {
    #![proptest_config(config())]

    #[test]
    fn done_refuses_exactly_a_repeat_that_changes_nothing(input in repeats()) {
        done_refuses_only_what_changes_nothing(done, input)?;
    }

    /// Recording `--integrated` again over what it recorded changes
    /// nothing.
    #[test]
    fn integrated_over_its_own_completion_changes_nothing(
        recorded in option::of(completion()),
        head in commit(),
    ) {
        let once = integrated(recorded, head.clone());
        prop_assert_eq!(integrated(Some(once.clone()), head), once);
    }

    /// Withdrawing refuses a space with no completion, and otherwise gives
    /// back the one it took.
    #[test]
    fn undone_gives_back_only_a_completion_it_took(taken in option::of(completion())) {
        let recorded = taken.clone().map(|taken| (taken, written()));
        let decided = undone(&space(), recorded, FollowUps::default());
        prop_assert_eq!(decided.ok().map(|(completion, _)| completion), taken);
    }
}

/// `done` as it would be if it forgot that closing threads changes a space.
fn done_ignoring_closed_threads(
    space: &Space,
    completion: &Completion,
    recorded: Recorded,
    request: Request,
) -> Result<FollowUps> {
    let recorded = Recorded {
        closed: Vec::new(),
        ..recorded
    };
    done(space, completion, recorded, request)
}

#[test]
fn a_broken_done_fails_with_the_smallest_input_that_shows_it() {
    let mut runner = TestRunner::new(Config {
        failure_persistence: None,
        ..config()
    });

    let failed = runner.run(&repeats(), |input| {
        done_refuses_only_what_changes_nothing(done_ignoring_closed_threads, input)
    });

    let Err(TestError::Fail(_, (_, recorded, request))) = failed else {
        panic!("the broken decision passed: {failed:?}");
    };
    let shown = (recorded.replaced, recorded.progressed, recorded.closed);
    assert_eq!(shown, (false, false, vec![ItemNumber::default()]));
    assert!(!request.runs_hook, "{request:?}");
}
