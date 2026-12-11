use quay_core::{
    Msg,
    views::{Main, thread::Content},
};

use super::*;

fn client() -> Client {
    Client::start(Sample::load().unwrap()).0
}

#[test]
fn it_opens_on_the_first_space_with_its_session() {
    let screen = client().screen();

    let Main::Thread(thread) = screen.main else {
        panic!("expected a thread, got {:?}", screen.main);
    };
    assert!(
        (thread.timeline.iter()).any(|item| matches!(item.content, Content::Work(_))),
        "{:?}",
        thread.timeline
    );
    assert!(!screen.sidebar.projects.is_empty());
}

#[test]
fn a_refused_write_returns_as_a_notice_or_the_composers_text() {
    let mut client = client();
    client.send(Msg::EditComposer("Ship it".to_owned()));

    client.send(Msg::SubmitComposer);

    let screen = client.screen();
    let Main::Thread(thread) = screen.main else {
        panic!("expected a thread, got {:?}", screen.main);
    };
    assert_eq!(thread.composer.text, "Ship it");
}
