use quay_core::{
    Msg,
    views::{Main, palette::Group, thread::Content},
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

#[test]
fn a_palette_item_the_user_points_at_runs_and_closes_the_palette() {
    let mut client = client();
    client.send(Msg::OpenPalette);
    let palette = client.screen().palette.expect("an open palette");
    let shown = shown_thread(&client);
    let other = (palette.groups.iter())
        .flat_map(|group| &group.items)
        .find(|item| item.group == Group::Threads && !item.title.contains(&shown))
        .expect("a thread besides the one that shows")
        .clone();

    client.run_palette_item(other.action.msg);

    let screen = client.screen();
    assert!(screen.palette.is_none(), "{:?}", screen.palette);
    assert!(
        other.title.contains(&shown_thread(&client)),
        "{} does not show: {:?}",
        other.title,
        screen.main
    );
}

/// The title of the thread the client shows.
fn shown_thread(client: &Client) -> String {
    match client.screen().main {
        Main::Thread(thread) => thread.header.title,
        main => panic!("expected a thread, got {main:?}"),
    }
}
