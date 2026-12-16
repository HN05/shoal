use crate::daemon::test_support::{
    chat, manager,
    readers::{NARROW, READING, allowed, workspace_beside_readers},
};
use crate::protocol::ThreadMethod;
use shoal_protocol::references::WrittenIn;
use shoal_protocol::space_names::SpaceSelector;
use shoal_protocol::threads::ThreadState;

/// A caller lists the threads of a workspace and a chat outside its subtree
/// as its `read_any_space` permission allows.
#[tokio::test]
async fn a_caller_lists_the_threads_of_every_space_it_reads() {
    let (temp, manager) = manager().await;
    let top = workspace_beside_readers(&manager, temp.path()).await;
    let aside = chat(&manager, "aside", "chat", None, None).await;
    for space in [&top.id, &aside.id] {
        let list = || ThreadMethod::ListThreads {
            space: Some(SpaceSelector::id(space)),
            state: ThreadState::All,
            for_user: false,
        };
        assert!(allowed(&manager, READING, list()).await);
        assert!(!allowed(&manager, NARROW, list()).await);
    }
}

#[test]
fn a_post_that_names_its_thread_s_key_is_no_reviewer_s_write() {
    let post = |expected| ThreadMethod::Post {
        thread: shoal_protocol::threads::ThreadNumber::Own(2),
        post: Box::new(shoal_protocol::threads::NewPost {
            text: "Which one?".into(),
            ..Default::default()
        }),
        attachments: Vec::new(),
        code: Vec::new(),
        edits: Vec::new(),
        expected,
        from: None,
        written_in: WrittenIn::HERE,
    };
    assert!(super::writes_review(&post(None)));
    assert!(!super::writes_review(&post(Some(40))));
}

/// A space that holds a thread another space opened lists it by the number
/// its own sequence gives it.
#[tokio::test]
async fn a_holder_lists_a_thread_by_its_own_number() {
    use crate::daemon::answer::Answer;
    use crate::daemon::test_support::caller_in;
    use crate::protocol::Body;
    use shoal_protocol::threads::{ThreadKind, ThreadOpening};

    let (_temp, manager) = manager().await;
    let lead = chat(&manager, "lead", "chat", None, None).await;
    let below = chat(&manager, "below", "chat", None, Some(&lead.id)).await;
    let open = |to: Option<SpaceSelector>| ThreadMethod::OpenThread {
        opening: ThreadOpening {
            body: Some("Which port?".into()),
            ..ThreadOpening::named("Port")
        },
        kind: Some(ThreadKind::Question),
        to,
        from: None,
        written_in: WrittenIn::HERE,
    };
    let (lead_caller, below_caller) = (
        caller_in(&SpaceSelector::id(&lead.id)),
        caller_in(&SpaceSelector::id(&below.id)),
    );
    // The space below takes its first number for a thread of its own.
    (super::handle(&manager, open(None), &below_caller).await).unwrap();
    let opened = open(Some(SpaceSelector::id(&below.id)));
    (super::handle(&manager, opened, &lead_caller).await).unwrap();

    let list = ThreadMethod::ListThreads {
        space: None,
        state: ThreadState::Open,
        for_user: false,
    };
    let answer = (super::handle(&manager, list, &below_caller).await).unwrap();
    let Answer::Body(Body::SpaceThreads(listing)) = answer else {
        panic!("a listing is answered with its threads");
    };
    let held = (listing.threads.iter())
        .find(|thread| thread.opened_by(&lead.id))
        .expect("the space below lists the thread it holds");
    assert_eq!(held.number.space, below.number);
    assert_eq!(held.number.item, 2);
}
