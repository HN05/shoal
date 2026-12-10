use super::*;
use proptest::prelude::*;

/// A candidate whose agent holds `mib` MiB, or has no reading.
fn candidate(space: &str, stoppable: bool, mib: Option<u64>) -> Candidate {
    Candidate {
        space: space.into(),
        stoppable,
        memory_bytes: mib.map(|mib| mib << 20),
    }
}

fn warned(candidates: &[Candidate]) -> Vec<String> {
    let mut warned: Vec<String> = (heaviest(candidates).into_iter())
        .map(ToString::to_string)
        .collect();
    warned.sort();
    warned
}

#[test]
fn the_spaces_holding_at_least_the_average_are_warned() {
    let candidates = [
        candidate("heavy", true, Some(900)),
        candidate("average", true, Some(500)),
        candidate("light", true, Some(100)),
        candidate("unread", true, None),
    ];
    assert_eq!(warned(&candidates), ["average", "heavy"]);
}

#[test]
fn a_space_protection_would_not_stop_is_neither_warned_nor_averaged() {
    let candidates = [
        candidate("kept", false, Some(5000)),
        candidate("heavy", true, Some(300)),
        candidate("light", true, Some(100)),
    ];
    assert_eq!(warned(&candidates), ["heavy"]);
}

#[test]
fn without_a_reading_every_space_is_warned() {
    let candidates = [
        candidate("unread", true, None),
        candidate("kept", false, Some(5000)),
    ];
    assert_eq!(warned(&candidates), ["kept", "unread"]);
}

fn candidates() -> impl Strategy<Value = Vec<Candidate>> {
    let candidate = (any::<bool>(), proptest::option::of(any::<u64>()));
    proptest::collection::vec(candidate, 0..6).prop_map(|candidates| {
        (candidates.into_iter().enumerate())
            .map(|(at, (stoppable, memory_bytes))| Candidate {
                space: format!("space-{at}").into(),
                stoppable,
                memory_bytes,
            })
            .collect()
    })
}

proptest! {
    #![proptest_config(shoal_core::test_support::properties::config())]

    /// Whenever a space protection could stop has a reading, the heaviest
    /// of them is warned, and no warned space holds less than one left out.
    #[test]
    fn the_warned_outweigh_the_rest(candidates in candidates()) {
        let warned = heaviest(&candidates);
        let read: Vec<&Candidate> = (candidates.iter())
            .filter(|candidate| candidate.stoppable && candidate.memory_bytes.is_some())
            .collect();
        if read.is_empty() {
            prop_assert_eq!(warned.len(), candidates.len());
            return Ok(());
        }
        prop_assert!(!warned.is_empty(), "{candidates:?}");
        let (taken, left): (Vec<&Candidate>, Vec<&Candidate>) =
            read.into_iter().partition(|candidate| warned.contains(&&candidate.space));
        prop_assert_eq!(taken.len(), warned.len());
        for taken in &taken {
            for left in &left {
                prop_assert!(taken.memory_bytes >= left.memory_bytes, "{candidates:?}");
            }
        }
    }
}
