use crate::daemon::test_support::{
    chat, manager,
    readers::{NARROW, READING, allowed, workspace_beside_readers},
};
use crate::protocol::ThreadMethod;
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
    };
    assert!(super::writes_review(&post(None)));
    assert!(!super::writes_review(&post(Some(40))));
}
