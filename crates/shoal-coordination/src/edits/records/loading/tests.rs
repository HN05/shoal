use shoal_protocol::code::Lines;

use super::*;

/// The first sample entry, of a command's edits for thread 1, as the
/// index keeps it while `thread` lasts.
fn loaded(thread: Option<i64>) -> Loaded {
    Loaded {
        indexed: Indexed {
            sequence: Sequence::new(40),
            space: SpaceId::from("work"),
            repository: "repo".into(),
            first: 1,
            last: 3,
            thread,
            made_at: UnixTime::from_seconds(1_795_721_037),
            blobs: Vec::new(),
        },
        at: UnixTime::from_seconds(1_795_721_037),
        body: super::super::body::tests::samples().remove(0),
    }
}

/// Each edit's number, author, thread, where it is now and its state.
fn summed(edits: Vec<Recorded>) -> Vec<(u32, EditAuthor, Option<i64>, String, CodeState)> {
    (edits.into_iter())
        .map(|edit| {
            let at = edit.latest.to_string();
            (
                edit.number,
                edit.author,
                edit.thread.as_ref().and_then(EditThread::local),
                at,
                edit.state,
            )
        })
        .collect()
}

#[test]
fn an_edit_without_a_state_record_is_as_its_entry_recorded_it() {
    let edits = loaded(Some(1)).recorded(&HashMap::new());
    assert_eq!(
        summed(edits.clone()),
        [
            (
                1,
                EditAuthor::Agent,
                Some(1),
                "src/lib.rs:6-7".into(),
                CodeState::Unchanged
            ),
            (
                2,
                EditAuthor::Mixed,
                Some(1),
                "src/lib.rs:11".into(),
                CodeState::Unchanged
            ),
            (
                3,
                EditAuthor::Others,
                None,
                "logo.png".into(),
                CodeState::Unchanged
            ),
        ]
    );
    assert_eq!(edits[0].original, edits[0].latest);
}

#[test]
fn an_edit_leaves_the_thread_it_was_recorded_for_once_the_thread_is_gone() {
    let threads: Vec<_> = (loaded(None).recorded(&HashMap::new()).into_iter())
        .map(|edit| edit.thread)
        .collect();
    assert_eq!(threads, [None, None, None]);
}

#[test]
fn a_state_record_says_who_made_an_edit_its_thread_and_where_it_went() {
    let claimed = Stated {
        thread: Some(EditThread::Local(5)),
        author: EditAuthor::Agent,
        latest: CodeAt {
            path: "logo.png".into(),
            lines: None,
            blob: None,
        },
        state: CodeState::Unchanged,
    };
    let followed = Stated {
        thread: None,
        author: EditAuthor::Mixed,
        latest: CodeAt {
            path: "src/main.rs".into(),
            lines: Some(Lines { start: 20, end: 20 }),
            blob: Some("5716ca5987cbf97d6bb54920bea6adde242d87e6".into()),
        },
        state: CodeState::Outdated,
    };
    let stated = HashMap::from([(2, followed), (3, claimed)]);
    let edits = loaded(Some(1)).recorded(&stated);
    assert_eq!(
        summed(edits.clone()),
        [
            (
                1,
                EditAuthor::Agent,
                Some(1),
                "src/lib.rs:6-7".into(),
                CodeState::Unchanged
            ),
            (
                2,
                EditAuthor::Mixed,
                None,
                "src/main.rs:21".into(),
                CodeState::Outdated
            ),
            (
                3,
                EditAuthor::Agent,
                Some(5),
                "logo.png".into(),
                CodeState::Unchanged
            ),
        ]
    );
    assert_eq!(edits[1].original.to_string(), "src/lib.rs:11");
    assert_eq!(edits[1].stated(), stated[&2]);
}
