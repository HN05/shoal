use std::sync::Arc;

use proptest::prelude::*;

use super::*;
use crate::test_kinds::{BY_TEXT, Note, Notes};

fn note(id: u8, text: u8) -> Note {
    Note {
        text: text.to_string(),
        ..Note::new(&id.to_string())
    }
}

#[test]
fn an_index_follows_each_put_and_removal() {
    let mut state = State::empty(&[Notes::info()]);
    let records = state.kind_mut(Notes::info());
    records.insert(Arc::new(note(1, 7)));
    records.insert(Arc::new(note(2, 7)));
    records.insert(Arc::new(note(1, 8)));
    records.remove(&Key::from("2"));
    let found = |text: &str| -> Vec<String> {
        (state.find::<Notes>(&BY_TEXT, &Key::from(text)))
            .map(|note| note.id.clone())
            .collect()
    };
    assert_eq!(found("7"), Vec::<String>::new());
    assert_eq!(found("8"), ["1"]);
}

proptest! {
    #![proptest_config(shoal_core::test_support::properties::config())]

    /// The indexes kept up to date through any puts and removals match
    /// the indexes built from the records they leave.
    #[test]
    fn kept_indexes_match_rebuilt_ones(changes in prop::collection::vec((any::<bool>(), 0u8..6, 0u8..3), 0..40)) {
        let mut state = State::empty(&[Notes::info()]);
        let records = state.kind_mut(Notes::info());
        for (put, id, text) in changes {
            match put {
                true => {
                    records.insert(Arc::new(note(id, text)));
                }
                false => {
                    records.remove(&Key::new(id.to_string()));
                }
            }
        }
        prop_assert_eq!(records.index_differing(&records.rebuilt()), None);
    }
}
