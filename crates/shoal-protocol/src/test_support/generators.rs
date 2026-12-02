//! Generators of the protocol's values for the property tests of crates
//! that use this one. Their flags, lists and options shrink towards false,
//! empty and none.
use proptest::{collection::vec, option, prelude::*};
use shoal_ids::space_ids::SpaceNumber;
use shoal_refs::test_support::commit;

use crate::{
    item_numbers::ItemNumber,
    model::{Completion, HandedBack},
};

/// Any completion, with a few files handed back at most.
pub fn completion() -> impl Strategy<Value = Completion> {
    let results = vec(handed_back(), 0..4);
    let texts = (option::of(line()), option::of(line()));
    (commit(), any::<bool>(), any::<bool>(), results, texts).prop_map(
        |(head, cleanup, integrated, results, (summary, error))| Completion {
            head,
            cleanup,
            integrated,
            results,
            summary,
            error,
        },
    )
}

/// The number of a thread or approval request of any space.
pub fn item_number() -> impl Strategy<Value = ItemNumber> {
    (any::<u32>(), any::<u32>()).prop_map(|(space, item)| ItemNumber {
        space: SpaceNumber::new(space),
        item,
    })
}

fn handed_back() -> impl Strategy<Value = HandedBack> {
    (any::<i64>(), line()).prop_map(|(id, name)| HandedBack { id, name })
}

/// Printable ASCII, short enough to read in a failure.
fn line() -> impl Strategy<Value = String> {
    "[ -~]{0,24}"
}
