use shoal_protocol::alerts::MarkedAlert;
use shoal_protocol::references::WrittenIn;
use shoal_protocol::reviews::{ReviewId, Severity};
use shoal_protocol::threads::ThreadOpening;
use shoal_protocol::{
    space_names::SpaceSelector,
    surfaces::Surface,
    threads::{
        Answer, NewPost, Outcome, OutcomeKind, Resolution, Resolving, Sender, Side, Thread,
        ThreadKind, ThreadNumber,
    },
};

use crate::{
    alerts::AlertKind,
    model::Workspace,
    scope::Caller,
    stand_in::{Fixture, Supplied},
};

pub(crate) struct Tree {
    pub(crate) fixture: Fixture,
    pub(crate) parent: Workspace,
    pub(crate) child: Workspace,
    pub(crate) sibling: Workspace,
    pub(crate) beside: Workspace,
}

pub(crate) async fn tree() -> Tree {
    tree_supplying(|_| {}).await
}

pub(crate) async fn tree_supplying(supply: impl FnOnce(&mut Supplied)) -> Tree {
    let fixture = Fixture::in_no_hub(supply).await;
    for name in ["parent", "child", "sibling", "beside"] {
        shoal_core::test_support::repository(fixture.root.path(), name);
    }
    let parent = fixture.workspace("parent", None).await;
    let child = fixture.workspace("child", Some(&parent.id)).await;
    let sibling = fixture.workspace("sibling", Some(&parent.id)).await;
    let beside = fixture.workspace("beside", None).await;
    for agent in [&parent, &child, &sibling] {
        fixture.run_agent(&agent.id);
    }
    Tree {
        fixture,
        parent,
        child,
        sibling,
        beside,
    }
}

pub(crate) fn caller(workspace: &Workspace) -> Caller {
    Caller::of_space(workspace.id.clone())
}

pub(crate) async fn reading(fixture: &Fixture, value: &str) -> Caller {
    let chat = fixture.chat("reader", "chat", None, None).await;
    fixture.give(&chat.id, &[&format!("read_any_space={value}")]);
    Caller::of_space(chat.id)
}

pub(crate) fn post(text: &str) -> NewPost {
    NewPost {
        text: text.into(),
        ..NewPost::default()
    }
}

pub(crate) fn full(thread: &Thread) -> ThreadNumber {
    ThreadNumber::Full(thread.number)
}

pub(crate) async fn open(fixture: &Fixture, from: &Caller, to: Option<&Workspace>) -> Thread {
    let to = to.map(|workspace| SpaceSelector::id(&workspace.id));
    fixture
        .coordination
        .open_thread(
            &**fixture,
            from,
            ThreadOpening::named("Which database?"),
            Some(ThreadKind::Question),
            to.as_ref(),
            &WrittenIn::HERE,
        )
        .await
        .unwrap()
}

pub(crate) async fn send(fixture: &Fixture, from: &Caller, thread: &Thread, text: &str) -> Thread {
    fixture
        .coordination
        .post_to_thread(
            &**fixture,
            from,
            full(thread),
            post(text),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            &WrittenIn::HERE,
        )
        .await
        .unwrap()
}

pub(crate) async fn kept(fixture: &Fixture, thread: &Thread) -> bool {
    let id = thread.id;
    (fixture.store())
        .read(move |db| Ok(super::stored::get(db.state(), id).is_some()))
        .await
        .unwrap()
}

pub(crate) async fn alerts(fixture: &Fixture, workspace: &Workspace) -> Vec<String> {
    (fixture.queued(&workspace.id).await.into_iter())
        .filter(|message| message.contains("hread"))
        .collect()
}

pub(crate) async fn users(fixture: &Fixture, kind: AlertKind) -> Vec<String> {
    let unread = fixture.notifications.list(true, 50).await.unwrap();
    (unread.into_iter())
        .filter(|alert| alert.kind == kind)
        .map(|alert| alert.message)
        .collect()
}

#[tokio::test]
async fn a_chat_receives_reply_instructions_without_an_edit_reminder() {
    let fixture = Fixture::in_no_hub(|_| {}).await;
    let chat = fixture.chat("parent", "chat", None, None).await;
    let child = fixture.workspace("child", Some(&chat.id)).await;
    fixture.run_agent(&chat.id);
    fixture.run_agent(&child.id);
    let from = caller(&child);
    let thread = open(&fixture, &from, None).await;
    let posted = send(&fixture, &from, &thread, "Which database?").await;
    let number = posted.read_by(Some(&chat.id)).number.thread().to_string();
    let messages = fixture.queued(&chat.id).await.join("\n");
    assert!(
        messages.contains(&format!("shoal send {number}")),
        "{messages}"
    );
    assert!(!messages.contains("thread switch"), "{messages}");
}

#[tokio::test]
async fn an_empty_thread_reaches_its_holder_with_its_first_post() {
    let tree = tree().await;
    let (fixture, child) = (&tree.fixture, caller(&tree.child));
    let thread = open(fixture, &child, None).await;
    assert_eq!(
        thread.holder.space().map(|holder| &holder.id),
        Some(&tree.parent.id)
    );
    assert_eq!(thread.number.space, tree.child.number);
    assert!(alerts(fixture, &tree.parent).await.is_empty());
    assert_eq!(
        fixture
            .coordination
            .waiting_here(&tree.child.id)
            .await
            .unwrap(),
        0
    );

    send(fixture, &child, &thread, "Postgres or SQLite?").await;
    let received = alerts(fixture, &tree.parent).await;
    assert_eq!(received.len(), 1, "{received:?}");
    let own = thread.number_of(&tree.parent.id).unwrap();
    assert!(
        received[0].contains(&own.thread().to_string()),
        "{}",
        received[0]
    );
    assert_eq!(
        fixture
            .coordination
            .waiting_here(&tree.child.id)
            .await
            .unwrap(),
        1
    );

    let answered = send(fixture, &caller(&tree.parent), &thread, "SQLite").await;
    assert_eq!(answered.awaits(), Some(Side::Opener));
    assert_eq!(
        fixture
            .coordination
            .waiting_here(&tree.child.id)
            .await
            .unwrap(),
        0
    );
    let replies = alerts(fixture, &tree.child).await;
    assert!(
        replies.iter().any(|reply| reply.contains("SQLite")),
        "{replies:?}"
    );
}

#[tokio::test]
async fn the_user_asks_a_space_and_hears_its_reply() {
    let tree = tree().await;
    let fixture = &tree.fixture;
    let thread = open(fixture, Caller::root(), Some(&tree.beside)).await;
    assert_eq!(thread.opener, Sender::User);
    assert_eq!(thread.number.space, tree.beside.number);
    send(fixture, Caller::root(), &thread, "How far along are you?").await;
    assert_eq!(alerts(fixture, &tree.beside).await.len(), 1);

    let replied = send(fixture, &caller(&tree.beside), &thread, "Halfway").await;
    assert!(replied.waits_for_user());
    let told = users(fixture, AlertKind::ThreadPosted).await;
    assert!(
        told.iter().any(|alert| alert.contains("Halfway")),
        "{told:?}"
    );
    let outsider = reading(fixture, "deny").await;
    assert!(
        fixture
            .coordination
            .thread(&**fixture, &outsider, full(&thread))
            .await
            .is_err()
    );
    let posted = fixture
        .coordination
        .post_to_thread(
            &**fixture,
            &outsider,
            full(&thread),
            post("Hi"),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            &WrittenIn::HERE,
        )
        .await;
    assert!(posted.is_err());
}

#[tokio::test]
async fn the_user_opens_a_thread_only_with_a_space() {
    let tree = tree().await;
    let opened = (tree.fixture)
        .coordination
        .open_thread(
            &*tree.fixture,
            Caller::root(),
            ThreadOpening::named("Which?"),
            Some(ThreadKind::Question),
            None,
            &WrittenIn::HERE,
        )
        .await;
    assert!(opened.is_err());
}

#[tokio::test]
async fn a_review_thread_is_never_opened_by_its_kind() {
    let tree = tree().await;
    let to = SpaceSelector::id(&tree.child.id);
    let opened = (tree.fixture)
        .coordination
        .open_thread(
            &*tree.fixture,
            Caller::root(),
            ThreadOpening::named("Unchecked length"),
            Some(ThreadKind::Review),
            Some(&to),
            &WrittenIn::HERE,
        )
        .await;
    assert!(opened.is_err());
}

#[tokio::test]
async fn a_holder_forwards_its_thread_up_and_down() {
    let tree = tree().await;
    let fixture = &tree.fixture;
    let thread = open(fixture, Caller::root(), Some(&tree.child)).await;
    send(fixture, Caller::root(), &thread, "Which port?").await;
    let child = caller(&tree.child);

    let forwarded = fixture
        .coordination
        .forward_thread(
            &**fixture,
            &child,
            full(&thread),
            None,
            Some("You chose it".into()),
            false,
            &WrittenIn::HERE,
        )
        .await
        .unwrap();
    assert_eq!(
        forwarded.holder.space().map(|holder| &holder.id),
        Some(&tree.parent.id)
    );
    let received = alerts(fixture, &tree.parent).await;
    assert!(
        received
            .iter()
            .any(|alert| alert.contains("Which port?") && alert.contains("You chose it")),
        "{received:?}"
    );
    assert!(
        fixture
            .coordination
            .thread(&**fixture, &child, full(&thread))
            .await
            .is_ok()
    );
    let again = fixture.coordination.forward_thread(
        &**fixture,
        &child,
        full(&thread),
        None,
        None,
        false,
        &WrittenIn::HERE,
    );
    assert!(again.await.is_err());

    let sibling = SpaceSelector::id(&tree.sibling.id);
    let parent = caller(&tree.parent);
    fixture
        .coordination
        .forward_thread(
            &**fixture,
            &parent,
            full(&thread),
            Some(&sibling),
            None,
            true,
            &WrittenIn::HERE,
        )
        .await
        .unwrap();
    send(fixture, Caller::root(), &thread, "Any news?").await;
    for linked in [&tree.sibling, &tree.child] {
        let news = alerts(fixture, linked).await;
        assert!(
            news.iter().any(|alert| alert.contains("Any news?")),
            "{news:?}"
        );
    }
    let unlinked = alerts(fixture, &tree.parent).await;
    assert!(
        !unlinked.iter().any(|alert| alert.contains("Any news?")),
        "{unlinked:?}"
    );
}

pub(crate) async fn forward(
    fixture: &Fixture,
    from: &Caller,
    thread: &Thread,
    to: Option<&Workspace>,
) -> anyhow::Result<Thread> {
    let to = to.map(|workspace| SpaceSelector::id(&workspace.id));
    (fixture.coordination)
        .forward_thread(
            &**fixture,
            from,
            full(thread),
            to.as_ref(),
            None,
            false,
            &WrittenIn::HERE,
        )
        .await
}

async fn resolve(fixture: &Fixture, from: &Caller, number: ThreadNumber) -> anyhow::Result<Thread> {
    let answered = Resolving {
        outcome: Some(OutcomeKind::Answered),
        ..Resolving::default()
    };
    (fixture.coordination)
        .resolve_thread(&**fixture, from, number, answered)
        .await
}

#[tokio::test]
async fn an_opener_passes_its_role_on_and_the_new_opener_numbers_the_thread() {
    let tree = tree().await;
    let fixture = &tree.fixture;
    let below = fixture.workspace("below", Some(&tree.child.id)).await;
    let child = caller(&tree.child);
    let thread = open(fixture, &child, Some(&below)).await;
    send(fixture, &child, &thread, "Which port?").await;
    assert!(
        forward(fixture, &child, &thread, Some(&below))
            .await
            .is_err()
    );

    let moved = forward(fixture, &child, &thread, None).await.unwrap();
    assert_eq!(moved.opener_id(), Some(&tree.parent.id));
    assert!(moved.number_of(&tree.parent.id).is_some());
    assert_eq!(moved.canonical(), thread.canonical());
    let told = alerts(fixture, &tree.parent).await;
    assert!(
        told.iter().any(|alert| alert.contains("Which port?")),
        "{told:?}"
    );
    let heard = alerts(fixture, &below).await;
    let own = moved.number_of(&below.id).unwrap();
    assert!(
        heard
            .iter()
            .any(|alert| alert.contains(&own.thread().to_string())),
        "{heard:?}"
    );

    let earlier = (fixture.coordination)
        .post_to_thread(
            &**fixture,
            &child,
            full(&moved),
            post("8080, if free"),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            &WrittenIn::HERE,
        )
        .await
        .unwrap();
    assert_eq!(earlier.last_post().unwrap().side, Some(Side::Opener));
    assert!(resolve(fixture, &child, full(&moved)).await.is_err());
    let resolved = resolve(fixture, &caller(&tree.parent), full(&moved))
        .await
        .unwrap();
    assert!(!resolved.is_open());
}

#[tokio::test]
async fn a_wait_follows_its_thread_past_a_new_opener() {
    let tree = tree().await;
    let fixture = &tree.fixture;
    let below = fixture.workspace("below", Some(&tree.child.id)).await;
    let child = caller(&tree.child);
    let thread = open(fixture, &child, Some(&below)).await;
    let asked = send(fixture, &child, &thread, "Which port?").await;
    let after = asked.last_post().unwrap().id;
    let moved = forward(fixture, &child, &thread, None).await.unwrap();
    let next = open(fixture, &child, Some(&below)).await;
    send(fixture, &child, &next, "Another question").await;
    send(fixture, &caller(&below), &moved, "8080").await;
    let awaited = (fixture.coordination).await_post_of(&**fixture, &child, thread.id, after);
    let replied = awaited.await.unwrap();
    assert_eq!(replied.id, thread.id);
    assert_eq!(replied.number, moved.number);

    let meant = |number| super::ThreadTarget {
        number,
        expected: Some(thread.id),
    };
    let posted = (fixture.coordination).post_to_thread(
        &**fixture,
        &child,
        meant(full(&next)),
        post("Never mind"),
        Vec::new(),
        Vec::new(),
        Vec::new(),
        &WrittenIn::HERE,
    );
    assert!(posted.await.is_err());
    let withdrawn = Resolving {
        outcome: Some(OutcomeKind::Withdrawn),
        ..Resolving::default()
    };
    let resolved =
        (fixture.coordination).resolve_thread(&**fixture, &child, meant(full(&next)), withdrawn);
    assert!(resolved.await.is_err());
    let at_its_number = (fixture.coordination).post_to_thread(
        &**fixture,
        &child,
        meant(full(&moved)),
        post("Still waiting"),
        Vec::new(),
        Vec::new(),
        Vec::new(),
        &WrittenIn::HERE,
    );
    assert!(at_its_number.await.is_ok());
}

#[tokio::test]
async fn the_user_passes_the_opener_s_role_of_its_thread_to_a_space() {
    let tree = tree().await;
    let fixture = &tree.fixture;
    let thread = open(fixture, Caller::root(), Some(&tree.child)).await;
    send(fixture, Caller::root(), &thread, "Which port?").await;
    assert!(
        forward(fixture, Caller::root(), &thread, None)
            .await
            .is_err()
    );

    let moved = forward(fixture, Caller::root(), &thread, Some(&tree.sibling))
        .await
        .unwrap();
    assert_eq!(moved.opener, Sender::Space);
    assert!(moved.number_of(&tree.sibling.id).is_some());
    assert_eq!(moved.canonical(), thread.canonical());
    let earlier = send(fixture, Caller::root(), &moved, "Any news?").await;
    assert_eq!(earlier.last_post().unwrap().side, Some(Side::Opener));
    let news = alerts(fixture, &tree.child).await;
    assert!(
        news.iter().any(|alert| alert.contains("Any news?")),
        "{news:?}"
    );
}

#[tokio::test]
async fn an_earlier_opener_that_holds_the_thread_now_answers_as_its_holder() {
    let tree = tree().await;
    let fixture = &tree.fixture;
    let thread = open(fixture, Caller::root(), Some(&tree.child)).await;
    send(fixture, Caller::root(), &thread, "Which port?").await;
    let moved = forward(fixture, Caller::root(), &thread, Some(&tree.sibling))
        .await
        .unwrap();
    forward(fixture, &caller(&tree.child), &moved, None)
        .await
        .unwrap();
    let held = forward(fixture, &caller(&tree.parent), &moved, None)
        .await
        .unwrap();
    assert_eq!(held.holder, shoal_protocol::threads::Holder::User);

    let answered = send(fixture, Caller::root(), &held, "8080").await;
    assert_eq!(answered.last_post().unwrap().side, Some(Side::Holder));
    assert_eq!(answered.awaits(), Some(Side::Opener));
}

#[tokio::test]
async fn a_thread_the_user_opened_never_goes_back_to_the_user() {
    let tree = tree().await;
    let fixture = &tree.fixture;
    let thread = open(fixture, Caller::root(), Some(&tree.beside)).await;
    send(fixture, Caller::root(), &thread, "Which port?").await;
    let beside = caller(&tree.beside);
    let up = fixture.coordination.forward_thread(
        &**fixture,
        &beside,
        full(&thread),
        None,
        None,
        false,
        &WrittenIn::HERE,
    );
    assert!(up.await.is_err());
    let kept = fixture
        .coordination
        .thread(&**fixture, Caller::root(), full(&thread))
        .await
        .unwrap();
    assert_eq!(
        kept.holder.space().map(|holder| &holder.id),
        Some(&tree.beside.id)
    );
}

#[tokio::test]
async fn a_post_that_would_outgrow_one_response_is_refused_whole() {
    let tree = tree().await;
    let fixture = &tree.fixture;
    let thread = open(fixture, Caller::root(), Some(&tree.beside)).await;
    let long = "x".repeat(shoal_protocol::threads::MAX_POST_LEN);
    let mut posted = 0;
    let refused = loop {
        let post = fixture.coordination.post_to_thread(
            &**fixture,
            Caller::root(),
            full(&thread),
            post(&long),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            &WrittenIn::HERE,
        );
        match post.await {
            Ok(_) => posted += 1,
            Err(error) => break error,
        }
    };
    assert!(format!("{refused:#}").contains("new thread"), "{refused:#}");
    let kept = fixture
        .coordination
        .thread(&**fixture, Caller::root(), full(&thread))
        .await
        .unwrap();
    assert_eq!(kept.posts.len(), posted);
    let bytes = serde_json::to_vec(&kept).unwrap().len();
    assert!(
        bytes <= shoal_protocol::threads::MAX_THREAD_BYTES,
        "{bytes}"
    );
}

#[tokio::test]
async fn the_opener_resolves_its_thread_and_takes_back_an_unread_notice() {
    let tree = tree().await;
    let fixture = &tree.fixture;
    let (child, parent) = (caller(&tree.child), caller(&tree.parent));
    let thread = open(fixture, &child, None).await;
    send(fixture, &child, &thread, "Postgres or SQLite?").await;
    assert_eq!(alerts(fixture, &tree.parent).await.len(), 1);

    let withdraw = OutcomeKind::Withdrawn;
    let by_holder = fixture
        .coordination
        .resolve_thread(
            &**fixture,
            &parent,
            full(&thread),
            Resolving {
                outcome: Some(withdraw),
                ..Resolving::default()
            },
        )
        .await;
    assert!(by_holder.is_err());
    let withdrawn = fixture
        .coordination
        .resolve_thread(
            &**fixture,
            &child,
            full(&thread),
            Resolving {
                outcome: Some(withdraw),
                ..Resolving::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(
        withdrawn.resolution.map(|resolution| resolution.outcome),
        Some(Outcome::Withdrawn { reason: None })
    );
    assert!(alerts(fixture, &tree.parent).await.is_empty());
    let resolved = fixture.coordination.post_to_thread(
        &**fixture,
        &child,
        full(&thread),
        post("More"),
        Vec::new(),
        Vec::new(),
        Vec::new(),
        &WrittenIn::HERE,
    );
    assert!(resolved.await.is_err());

    let reopened = fixture
        .coordination
        .resolve_thread(&**fixture, &child, full(&thread), Resolving::default())
        .await
        .unwrap();
    assert!(reopened.is_open());
    assert_eq!(
        fixture
            .coordination
            .waiting_here(&tree.child.id)
            .await
            .unwrap(),
        1
    );
}

/// How the holder took part in a thread before its opener withdrew it.
#[derive(Debug, Clone, Copy)]
enum TookPart {
    Read,
    /// Read the alert, which a busy machine pruned since.
    ReadPruned,
    /// Answered without reading the alert.
    Answered,
}

/// Mark read the alerts `holder` keeps, and prune them when `pruned`.
async fn read_alerts(fixture: &Fixture, holder: &Workspace, pruned: bool) {
    let holder = holder.id.clone();
    (fixture.store())
        .write(move |tx| {
            let state = tx.state();
            let kept = shoal_daemon_base::alerts::of_recipient(&state, Some(&holder));
            let marks: Vec<MarkedAlert> = (kept.into_iter())
                .map(|kept| MarkedAlert {
                    id: kept.id,
                    seq: kept.seq,
                })
                .collect();
            drop(state);
            for mark in &marks {
                shoal_daemon_base::alerts::mark_read(tx, Some(&holder), *mark);
            }
            if pruned {
                shoal_daemon_base::alerts::delete_for(
                    tx,
                    Some(&holder),
                    marks.iter().map(|mark| mark.id),
                );
            }
            Ok(())
        })
        .await
        .unwrap();
}

#[tokio::test]
async fn a_holder_that_took_part_hears_of_the_withdrawal_once() {
    for took_part in [TookPart::Read, TookPart::ReadPruned, TookPart::Answered] {
        let tree = tree().await;
        let fixture = &tree.fixture;
        let child = caller(&tree.child);
        let thread = open(fixture, &child, None).await;
        send(fixture, &child, &thread, "Postgres or SQLite?").await;
        match took_part {
            TookPart::Read => read_alerts(fixture, &tree.parent, false).await,
            TookPart::ReadPruned => read_alerts(fixture, &tree.parent, true).await,
            TookPart::Answered => {
                send(fixture, &caller(&tree.parent), &thread, "SQLite").await;
            }
        }
        send(fixture, &child, &thread, "Or neither?").await;
        let withdraw = Resolving {
            outcome: Some(OutcomeKind::Withdrawn),
            ..Resolving::default()
        };
        (fixture.coordination)
            .resolve_thread(&**fixture, &child, full(&thread), withdraw)
            .await
            .unwrap();
        let told = alerts(fixture, &tree.parent).await;
        assert_eq!(told.len(), 1, "{took_part:?}: {told:?}");
        assert!(!told[0].contains("Or neither?"), "{took_part:?}: {told:?}");
    }
}

#[tokio::test]
async fn a_resolution_by_an_opener_whose_role_went_up_meanwhile_is_refused() {
    let tree = tree().await;
    let fixture = &tree.fixture;
    let below = fixture.workspace("below", Some(&tree.child.id)).await;
    let child = caller(&tree.child);
    let seen = open(fixture, &child, Some(&below)).await;
    send(fixture, &child, &seen, "Which port?").await;
    forward(fixture, &child, &seen, None).await.unwrap();
    let resolution = Resolution {
        outcome: Outcome::Withdrawn { reason: None },
        by: Sender::Space,
        by_space: Some(tree.child.id.clone()),
        resolved_at: crate::time::UnixTime::now(),
    };
    let by = tree.child.name.to_string();
    let recorded =
        (fixture.coordination).record_resolution(&seen, Side::Opener, Some(resolution), by);
    let refused = recorded.await.unwrap_err();
    assert!(
        format!("{refused:#}").contains("opens thread"),
        "{refused:#}"
    );
    let thread = fixture.coordination.thread_by_id(seen.id).await.unwrap();
    assert!(thread.unwrap().is_open());
}

#[tokio::test]
async fn an_undo_that_finds_its_thread_reopened_meanwhile_tells_no_one_again() {
    let tree = tree().await;
    let fixture = &tree.fixture;
    let child = caller(&tree.child);
    let thread = open(fixture, &child, None).await;
    send(fixture, &child, &thread, "Postgres or SQLite?").await;
    let seen = resolve(fixture, &child, full(&thread)).await.unwrap();
    let reopen = (fixture.coordination).resolve_thread(
        &**fixture,
        &child,
        full(&thread),
        Resolving::default(),
    );
    let reopened = reopen.await.unwrap();
    let told = alerts(fixture, &tree.parent).await;
    let by = tree.child.name.to_string();
    let recorded = (fixture.coordination).record_resolution(&seen, Side::Opener, None, by);
    let (again, _) = recorded.await.unwrap();
    assert!(again.is_open());
    assert_eq!(again.posts.len(), reopened.posts.len());
    assert_eq!(alerts(fixture, &tree.parent).await, told);
}

fn asking(text: &str, choices: &[&str], recommended: Option<&str>) -> NewPost {
    let choices: Vec<String> = choices.iter().map(|choice| (*choice).to_owned()).collect();
    NewPost {
        ui: Some(Surface::choices(&choices, recommended, None)),
        ..post(text)
    }
}

async fn post_as(
    fixture: &Fixture,
    thread: &Thread,
    caller: &Caller,
    post: NewPost,
) -> anyhow::Result<Thread> {
    (fixture.coordination.post_to_thread(
        &**fixture,
        caller,
        full(thread),
        post,
        Vec::new(),
        Vec::new(),
        Vec::new(),
        &WrittenIn::HERE,
    ))
    .await
}

fn answering(action: &str, on: Option<i64>) -> NewPost {
    NewPost {
        answer: Some(Answer {
            post: on,
            action: action.to_owned(),
            ..Answer::default()
        }),
        ..NewPost::default()
    }
}

#[tokio::test]
async fn a_long_post_keeps_the_commands_that_answer_its_surface() {
    let tree = tree().await;
    let fixture = &tree.fixture;
    let child = caller(&tree.child);
    let thread = open(fixture, &child, None).await;
    let long = "word ".repeat(shoal_protocol::threads::MAX_POST_LEN / 5 - 1);
    let asked = asking(&long, &["Postgres", "SQLite"], None);
    post_as(fixture, &thread, &child, asked).await.unwrap();
    let delivered = alerts(fixture, &tree.parent).await;
    let alert = delivered.last().unwrap();
    assert!(alert.len() <= crate::validate::MAX_AGENT_MESSAGE_LEN);
    assert!(alert.contains("shows the rest"), "{alert}");
    assert!(alert.contains("--action 2"), "{alert}");
    assert!(alert.contains("thread forward"), "{alert}");
}

#[tokio::test]
async fn an_alert_with_more_actions_than_fit_keeps_its_reply_hint() {
    let tree = tree().await;
    let fixture = &tree.fixture;
    let child = caller(&tree.child);
    let thread = open(fixture, &child, None).await;
    let choices: Vec<String> = (0..60)
        .map(|number| format!("{number} {}", "option ".repeat(20)))
        .collect();
    let choices: Vec<&str> = choices.iter().map(String::as_str).collect();
    let asked = asking("Which?", &choices, None);
    post_as(fixture, &thread, &child, asked).await.unwrap();
    let delivered = alerts(fixture, &tree.parent).await;
    let alert = delivered.last().unwrap();
    assert!(alert.len() <= crate::validate::MAX_AGENT_MESSAGE_LEN);
    assert!(alert.contains("--action 1"), "{alert}");
    assert!(!alert.contains("--action 60"), "{alert}");
    assert!(alert.contains("shows the rest"), "{alert}");
    assert!(alert.contains("thread forward"), "{alert}");
}

#[tokio::test]
async fn an_answer_s_own_text_fits_a_post_whatever_its_label() {
    let tree = tree().await;
    let fixture = &tree.fixture;
    let (child, parent) = (caller(&tree.child), caller(&tree.parent));
    let thread = open(fixture, &child, None).await;
    let long = "x".repeat(shoal_protocol::threads::MAX_POST_LEN + 10);
    post_as(
        fixture,
        &thread,
        &child,
        asking("Which?", &[" ", &long], None),
    )
    .await
    .unwrap();
    let blank = post_as(fixture, &thread, &parent, answering("1", None))
        .await
        .unwrap();
    assert_eq!(blank.last_post().unwrap().post.text, "1");
    post_as(
        fixture,
        &thread,
        &child,
        asking("Again?", &[" ", &long], None),
    )
    .await
    .unwrap();
    let cut = post_as(fixture, &thread, &parent, answering("2", None))
        .await
        .unwrap();
    let text = &cut.last_post().unwrap().post.text;
    assert!(text.len() <= shoal_protocol::threads::MAX_POST_LEN);
    assert!(text.ends_with('…'));
}

#[tokio::test]
async fn an_answer_checked_before_a_newer_surface_arrived_is_refused() {
    let tree = tree().await;
    let fixture = &tree.fixture;
    let child = caller(&tree.child);
    let thread = open(fixture, &child, None).await;
    let asked = asking("Which?", &["Postgres", "SQLite"], None);
    let first = post_as(fixture, &thread, &child, asked).await.unwrap();
    let first = first.last_post().unwrap().id;
    let asked = asking("Which cache?", &["Redis", "None"], None);
    let newer = post_as(fixture, &thread, &child, asked).await.unwrap();
    let poster = super::posting::Poster {
        side: Some(Side::Holder),
        sender: Sender::Space,
        space: Some(shoal_protocol::threads::ThreadSpace::here(
            tree.parent.id.clone(),
        )),
        seen: newer.holder.clone(),
    };
    let stale = NewPost {
        answer: Some(Answer {
            post: Some(first),
            action: "1".into(),
            ..Answer::default()
        }),
        ..post("Postgres")
    };
    let (id, records) = (thread.id, fixture.coordination.records.clone());
    let recorded = fixture.coordination.store.write(move |tx| {
        let attached = super::posting::Attached::default();
        super::posting::record_post(tx, id, &poster, &stale, attached, false, &*records).map(|_| ())
    });
    let refused = recorded.await.unwrap_err();
    assert!(refused.to_string().contains("answer #2"), "{refused:#}");
}

#[tokio::test]
async fn an_answer_takes_an_action_of_the_other_side_s_latest_surface() {
    let tree = tree().await;
    let fixture = &tree.fixture;
    let (child, parent) = (caller(&tree.child), caller(&tree.parent));
    let thread = open(fixture, &child, None).await;
    let asked = post_as(
        fixture,
        &thread,
        &child,
        asking("Which database?", &["Postgres", "SQLite"], Some("SQLite")),
    );
    let first = asked.await.unwrap().last_post().unwrap().id;
    let unknown = post_as(fixture, &thread, &parent, answering("3", None))
        .await
        .unwrap_err();
    assert!(unknown.to_string().contains("it has 1, 2"), "{unknown:#}");
    let own = post_as(fixture, &thread, &child, answering("1", None))
        .await
        .unwrap_err();
    assert!(own.to_string().contains("no surface from"), "{own:#}");

    let asked = post_as(
        fixture,
        &thread,
        &child,
        asking("And the cache?", &["Redis", "None"], None),
    );
    let second = asked.await.unwrap().last_post().unwrap().id;
    let older = post_as(fixture, &thread, &parent, answering("2", Some(first)))
        .await
        .unwrap_err();
    assert!(older.to_string().contains("answer #2"), "{older:#}");
    let answered = post_as(fixture, &thread, &parent, answering("1", Some(second)))
        .await
        .unwrap();
    let answer = answered.last_post().unwrap();
    assert_eq!(answer.post.text, "Redis");
    assert_eq!(
        answer.post.answer.as_ref().map(|answer| answer.post),
        Some(Some(second))
    );
}

#[tokio::test]
async fn the_offer_a_caller_answers_is_the_other_side_s_latest_surface() {
    let tree = tree().await;
    let fixture = &tree.fixture;
    let (child, parent) = (caller(&tree.child), caller(&tree.parent));
    let thread = open(fixture, &child, None).await;
    let asking = asking("Which database?", &["Postgres", "SQLite"], None);
    let asked = post_as(fixture, &thread, &child, asking).await.unwrap();
    let asked = asked.last_post().unwrap().id;
    let offer = |caller| {
        let offer = fixture
            .coordination
            .answered_offer(&**fixture, caller, full(&thread));
        async { offer.await.unwrap().map(|post| post.id) }
    };
    assert_eq!(offer(&parent).await, Some(asked));
    assert_eq!(offer(&child).await, None);
}

#[tokio::test]
async fn a_thread_numbers_its_posts_from_1_in_the_order_they_arrive() {
    let tree = tree().await;
    let fixture = &tree.fixture;
    let thread = open(fixture, Caller::root(), Some(&tree.child)).await;
    send(fixture, Caller::root(), &thread, "Which port?").await;
    send(fixture, &caller(&tree.child), &thread, "Port 8080").await;
    let thread = send(fixture, Caller::root(), &thread, "Which host?").await;
    let numbers: Vec<(u32, &str)> = (thread.posts.iter())
        .map(|post| (post.number, post.post.text.as_str()))
        .collect();
    assert_eq!(
        numbers,
        [(1, "Which port?"), (2, "Port 8080"), (3, "Which host?")]
    );
}

#[tokio::test]
async fn a_space_that_linked_a_thread_receives_its_new_posts() {
    let tree = tree().await;
    let fixture = &tree.fixture;
    let thread = open(fixture, Caller::root(), Some(&tree.child)).await;
    let watcher = SpaceSelector::id(&tree.beside.id);
    let narrow = reading(fixture, "deny").await;
    let own = SpaceSelector::id(&narrow.space_id);
    let outside =
        (fixture.coordination).link_thread(&**fixture, &narrow, &own, thread.number, true);
    assert!(outside.await.is_err());
    let parent = caller(&tree.parent);
    (fixture.coordination.link_thread(
        &**fixture,
        &parent,
        &SpaceSelector::id(&tree.parent.id),
        thread.number,
        true,
    ))
    .await
    .unwrap();
    (fixture
        .coordination
        .link_thread(&**fixture, Caller::root(), &watcher, thread.number, true))
    .await
    .unwrap();
    send(fixture, Caller::root(), &thread, "Which port?").await;
    for linker in [&tree.beside, &tree.parent] {
        let linked = alerts(fixture, linker).await;
        assert!(
            linked.iter().any(|alert| alert.contains("Which port?")),
            "{linked:?}"
        );
    }
    (fixture
        .coordination
        .link_thread(&**fixture, Caller::root(), &watcher, thread.number, false))
    .await
    .unwrap();
    send(fixture, Caller::root(), &thread, "Any news?").await;
    let unlinked = alerts(fixture, &tree.beside).await;
    assert!(
        !unlinked.iter().any(|alert| alert.contains("Any news?")),
        "{unlinked:?}"
    );
}

#[tokio::test]
async fn a_space_that_forwarded_a_question_still_answers_it_for_the_holder() {
    let tree = tree().await;
    let fixture = &tree.fixture;
    let (child, parent) = (caller(&tree.child), caller(&tree.parent));
    let thread = open(fixture, &child, None).await;
    let asked = asking("Which database?", &["Postgres", "SQLite"], None);
    (fixture.coordination.post_to_thread(
        &**fixture,
        &child,
        full(&thread),
        asked,
        Vec::new(),
        Vec::new(),
        Vec::new(),
        &WrittenIn::HERE,
    ))
    .await
    .unwrap();
    (fixture.coordination.forward_thread(
        &**fixture,
        &parent,
        full(&thread),
        None,
        None,
        false,
        &WrittenIn::HERE,
    ))
    .await
    .unwrap();
    let before = alerts(fixture, &tree.child).await.len();

    let answered = fixture
        .coordination
        .post_to_thread(
            &**fixture,
            &parent,
            full(&thread),
            answering("1", None),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            &WrittenIn::HERE,
        )
        .await
        .unwrap();
    let answer = answered.last_post().unwrap();
    assert_eq!(answer.side, Some(Side::Holder));
    assert_eq!(answer.post.text, "Postgres");
    assert_eq!(answered.awaits(), Some(Side::Opener));
    let replies = alerts(fixture, &tree.child).await;
    assert_eq!(replies.len(), before + 1, "{replies:?}");
    let told = users(fixture, AlertKind::ThreadPosted).await;
    assert!(
        told.iter().any(|alert| alert.contains("Postgres")),
        "{told:?}"
    );
}

#[tokio::test]
async fn a_participant_posts_to_both_sides_without_taking_a_turn() {
    let tree = tree().await;
    let fixture = &tree.fixture;
    let below = fixture.workspace("below", Some(&tree.beside.id)).await;
    fixture.run_agent(&below.id);
    let thread = open(fixture, &caller(&below), None).await;
    send(fixture, &caller(&below), &thread, "Which port?").await;
    let beside = caller(&tree.beside);
    let choosing = fixture.coordination.post_to_thread(
        &**fixture,
        &beside,
        full(&thread),
        asking("Pick one", &["8080", "9090"], None),
        Vec::new(),
        Vec::new(),
        Vec::new(),
        &WrittenIn::HERE,
    );
    assert!(choosing.await.is_err());

    let joined = send(fixture, &beside, &thread, "8080 is free here").await;
    assert_eq!(joined.last_post().unwrap().side, None);
    assert!(joined.waits_for_user());
    let heard = alerts(fixture, &below).await;
    assert!(
        heard
            .iter()
            .any(|alert| alert.contains("8080 is free here")),
        "{heard:?}"
    );
    let told = users(fixture, AlertKind::ThreadPosted).await;
    assert!(
        told.iter().any(|alert| alert.contains("8080 is free here")),
        "{told:?}"
    );
    send(fixture, Caller::root(), &thread, "Take 8080").await;
    let replies = alerts(fixture, &tree.beside).await;
    assert!(
        replies.iter().any(|alert| alert.contains("Take 8080")),
        "{replies:?}"
    );
}

#[tokio::test]
async fn a_bare_number_names_a_thread_of_the_callers_own_space() {
    let tree = tree().await;
    let fixture = &tree.fixture;
    let child = caller(&tree.child);
    let thread = open(fixture, &child, None).await;
    let own = ThreadNumber::Own(thread.number.item);
    assert_eq!(
        fixture
            .coordination
            .thread(&**fixture, &child, own)
            .await
            .unwrap()
            .id,
        thread.id
    );
    assert!(
        fixture
            .coordination
            .thread(&**fixture, Caller::root(), own)
            .await
            .is_err()
    );
}

pub(crate) async fn finding(
    fixture: &Fixture,
    workspace: &Workspace,
    reviewer: &Workspace,
) -> Thread {
    finding_of(fixture, workspace, reviewer, Severity::ShouldFix).await
}

pub(crate) async fn finding_of(
    fixture: &Fixture,
    workspace: &Workspace,
    reviewer: &Workspace,
    severity: Severity,
) -> Thread {
    let (id, reviewer) = (workspace.id.clone(), reviewer.id.clone());
    (fixture.store())
        .write(move |tx| {
            let review = ReviewId(1);
            let thread = super::findings::open(
                tx,
                &super::findings::FindingThread {
                    review,
                    reviewer: &reviewer,
                    workspace: &id,
                    severity,
                    title: "Unclear",
                    body: "Name it.",
                    code: Vec::new(),
                },
            )?;
            super::findings::release_of_review(tx, review)?;
            Ok(super::findings::by_ids(&tx.read(), &[thread])?.remove(0))
        })
        .await
        .unwrap()
}

#[tokio::test]
async fn a_forge_comment_opens_a_finding_the_user_wrote() {
    let tree = tree().await;
    let fixture = &tree.fixture;
    let workspace = tree.child.id.clone();
    let opened = (fixture.store())
        .write(move |tx| {
            let comment = super::findings::ForgeComment {
                review: ReviewId(1),
                workspace: &workspace,
                author: "ann",
                body: "Rename it.\nIt reads as a count.",
                post: "**ann** on the forge:\n\nRename it.",
                code: Vec::new(),
            };
            let thread = super::findings::open_forge_comment(tx, &comment)?;
            Ok(super::findings::by_ids(&tx.read(), &[thread])?.remove(0))
        })
        .await
        .unwrap();
    assert_eq!(opened.name, "Rename it.");
    let finding = opened.finding.expect("it is a finding");
    assert!(
        !finding.reviewer && finding.severity.is_none(),
        "{finding:?}"
    );
    let first = &opened.posts[0];
    assert_eq!(first.sender, Sender::User);
    assert_eq!(first.post.text, "**ann** on the forge:\n\nRename it.");
}

#[tokio::test]
async fn the_user_s_threads_list_past_larger_newer_threads() {
    let tree = tree().await;
    let fixture = &tree.fixture;
    let asked = open(fixture, Caller::root(), Some(&tree.beside)).await;
    send(fixture, &caller(&tree.beside), &asked, "Which port?").await;
    let long = "x".repeat(shoal_protocol::threads::MAX_POST_LEN);
    for space in [&tree.child, &tree.sibling] {
        let thread = open(fixture, Caller::root(), Some(space)).await;
        while (fixture.coordination.post_to_thread(
            &**fixture,
            Caller::root(),
            full(&thread),
            post(&long),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            &WrittenIn::HERE,
        ))
        .await
        .is_ok()
        {}
    }
    let open = shoal_protocol::threads::ThreadState::Open;
    let all = fixture
        .coordination
        .threads(&**fixture, Caller::root(), None, open, false)
        .await
        .unwrap();
    assert!(!all.threads.iter().any(|thread| thread.id == asked.id));
    let mine = fixture
        .coordination
        .threads(&**fixture, Caller::root(), None, open, true)
        .await
        .unwrap();
    let numbers: Vec<_> = mine.threads.iter().map(|thread| thread.number).collect();
    assert_eq!(numbers, [asked.number]);
}

#[tokio::test]
async fn a_thread_that_holds_its_posts_reaches_nobody_and_its_holder_takes_no_side() {
    let tree = tree().await;
    let fixture = &tree.fixture;
    let thread = open(fixture, Caller::root(), Some(&tree.child)).await;
    let id = thread.id;
    fixture
        .store()
        .write(move |tx| {
            let thread = super::stored::read(&tx.state(), id)?;
            super::stored::put(
                tx,
                super::stored::StoredThread {
                    held: true,
                    ..thread
                },
            );
            Ok(())
        })
        .await
        .unwrap();
    let posted = send(fixture, Caller::root(), &thread, "Call it retries").await;
    assert!(posted.held);
    assert!(alerts(fixture, &tree.child).await.is_empty());
    let child = caller(&tree.child);
    let replied = fixture.coordination.post_to_thread(
        &**fixture,
        &child,
        full(&thread),
        post("Done"),
        Vec::new(),
        Vec::new(),
        Vec::new(),
        &WrittenIn::HERE,
    );
    assert!(replied.await.is_err());
}

#[test]
fn a_thread_larger_than_a_frame_stays_listed_with_older_ones() {
    let thread = |id: i64, posts: usize| -> Thread {
        let choices: Vec<String> = (1..=20).map(|number| format!("choice {number}")).collect();
        let post = |post: usize| {
            serde_json::json!({"id": post, "number": post, "created_at": 0, "side": "holder", "sender": "space",
                "text": "Which?", "ui": Surface::choices(&choices, None, None)})
        };
        serde_json::from_value(serde_json::json!({
            "id": id, "space_number": 2, "item": id, "space_id": "w1", "space": "cache",
            "kind": "question", "name": "Which?", "opener": "space",
            "holder": {"kind": "user"}, "created_at": 0,
            "posts": (1..=posts).map(post).collect::<Vec<_>>(),
        }))
        .unwrap()
    };
    let migrated = thread(3, 40);
    assert!(serde_json::to_vec(&migrated).unwrap().len() > crate::protocol::MAX_FRAME);
    let listing =
        super::reading::newest_that_fit(vec![thread(1, 0), thread(2, 0), migrated]).unwrap();
    let ids: Vec<i64> = listing.threads.iter().map(|thread| thread.id).collect();
    assert_eq!((ids, listing.omitted), (vec![1, 2, 3], 0));
}

#[tokio::test]
async fn opening_posting_in_and_resolving_a_thread_reach_its_space_s_log() {
    use shoal_protocol::events::{EventKind, SpaceEvent};
    let tree = tree().await;
    let fixture = &tree.fixture;
    let thread = open(fixture, Caller::root(), Some(&tree.beside)).await;
    send(fixture, Caller::root(), &thread, "How far along are you?").await;
    resolve(fixture, Caller::root(), full(&thread))
        .await
        .unwrap();
    let space = tree.beside.id.clone();
    let logged = (fixture.store())
        .read(move |db| {
            let kinds = [
                EventKind::ThreadOpened,
                EventKind::ThreadPosted,
                EventKind::ThreadResolved,
            ];
            kinds
                .iter()
                .map(|kind| shoal_daemon_base::events::newest_of(db, &space, &[*kind]))
                .collect::<anyhow::Result<Vec<_>>>()
        })
        .await
        .unwrap();
    let shown: Vec<String> = (logged.into_iter().flatten())
        .map(|details| match details.event {
            SpaceEvent::ThreadOpened { thread }
            | SpaceEvent::ThreadPosted { thread }
            | SpaceEvent::ThreadResolved { thread } => format!(
                "{} {} {:?} {:?} {:?}",
                thread.number.thread(),
                thread.name,
                thread.sender,
                thread.text,
                thread.outcome
            ),
            other => format!("{other:?}"),
        })
        .collect();
    let number = thread.number;
    assert_eq!(
        shown,
        [
            format!(
                "{number} Which database? None None None",
                number = number.thread()
            ),
            format!(
                "{number} Which database? Some(\"the user\") Some(\"How far along are you?\") None",
                number = number.thread()
            ),
            format!(
                "{number} Which database? None None Some(Answered)",
                number = number.thread()
            ),
        ]
    );
}

#[tokio::test]
async fn a_held_thread_reaches_its_space_s_log_only_once_released() {
    use shoal_protocol::events::EventKind;
    let tree = tree().await;
    let (id, reviewer) = (tree.child.id.clone(), tree.sibling.id.clone());
    (tree.fixture.store())
        .write(move |tx| {
            let opened = |db: &rusqlite::Connection| {
                shoal_daemon_base::events::newest_of(db, &id, &[EventKind::ThreadOpened])
                    .map(|event| event.is_some())
            };
            let review = ReviewId(1);
            super::findings::open(
                tx,
                &super::findings::FindingThread {
                    review,
                    reviewer: &reviewer,
                    workspace: &id,
                    severity: Severity::ShouldFix,
                    title: "Unclear",
                    body: "Name it.",
                    code: Vec::new(),
                },
            )?;
            let held = opened(tx)?;
            super::findings::release_of_review(tx, review)?;
            assert_eq!((held, opened(tx)?), (false, true));
            Ok(())
        })
        .await
        .unwrap();
}

/// Whether [`super::awaits_answer`] and, for every kind of thread, a waiting
/// thread hold for the threads `workspace` opened.
async fn awaited(fixture: &Fixture, workspace: &Workspace) -> (bool, bool) {
    let id = workspace.id.clone();
    (fixture.store())
        .read(move |db| {
            Ok((
                super::awaits_answer(db, &id)?,
                super::waiting_count(db, &id)? > 0,
            ))
        })
        .await
        .unwrap()
}

#[tokio::test]
async fn a_question_awaits_its_answer_until_the_holder_posts_and_a_finding_awaits_none() {
    let tree = tree().await;
    let fixture = &tree.fixture;
    let parent = caller(&tree.parent);
    let thread = open(fixture, &parent, Some(&tree.child)).await;
    assert_eq!(awaited(fixture, &tree.parent).await, (false, false));
    send(fixture, &parent, &thread, "Which port?").await;
    assert_eq!(awaited(fixture, &tree.parent).await, (true, true));

    send(fixture, &caller(&tree.child), &thread, "8080").await;
    assert_eq!(awaited(fixture, &tree.parent).await, (false, false));

    finding(fixture, &tree.child, &tree.parent).await;
    assert_eq!(awaited(fixture, &tree.parent).await, (false, true));
}
