use shoal_ids::move_tickets::MoveTicket;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::hub::notices::ThreadChange;
use shoal_protocol::references::WrittenIn;
use shoal_protocol::space_names::SpaceSelector;
use shoal_protocol::threads::{
    CloseCause, NewPost, Outcome, Sender, Thread, ThreadKind, ThreadNumber, ThreadOpening,
};

use super::transfer::{exporter, import, importer};
use crate::daemon::{Manager, test_support::caller_in};
use crate::model::Workspace;
use crate::removal::{InspectionPolicy, UnsavedWork};
use crate::transfer::Carrying;

const REMOVED: ThreadChange = ThreadChange::Removed { completion: None };

async fn asking(
    exporting: &Manager,
    repo: &crate::model::Repository,
) -> (Workspace, Workspace, Thread) {
    let create = |name: &str| exporting.create_workspace(&repo.id, name.into(), None, None, None);
    let (moving, holder) = (
        create("moving").await.unwrap(),
        create("holder").await.unwrap(),
    );
    let caller = caller_in(&SpaceSelector::id(&moving.id));
    let thread = (exporting.coordination.open_thread(
        exporting,
        &caller,
        ThreadOpening::named("Which database?"),
        Some(ThreadKind::Question),
        Some(&SpaceSelector::id(&holder.id)),
        &WrittenIn::HERE,
    ))
    .await
    .unwrap();
    let thread = post(exporting, &moving.id, &thread, "Postgres or SQLite?").await;
    (moving, holder, thread)
}

async fn post(manager: &Manager, space: &SpaceId, thread: &Thread, text: &str) -> Thread {
    let caller = caller_in(&SpaceSelector::id(space));
    let post = NewPost {
        text: text.into(),
        ..NewPost::default()
    };
    (manager.coordination.post_to_thread(
        manager,
        &caller,
        ThreadNumber::Own(thread.number.item),
        post,
        Vec::new(),
        Vec::new(),
        Vec::new(),
        &WrittenIn::HERE,
    ))
    .await
    .unwrap()
}

async fn arrived(manager: &Manager, space: &SpaceId, thread: &Thread) -> Thread {
    let caller = caller_in(&SpaceSelector::id(space));
    let number = ThreadNumber::Own(thread.number.item);
    (manager.coordination.thread(manager, &caller, number))
        .await
        .unwrap()
}

fn texts(thread: &Thread) -> Vec<(Sender, &str)> {
    (thread.posts.iter())
        .map(|post| (post.sender, post.post.text.as_str()))
        .collect()
}

async fn moved_after(heard: &[(u64, ThreadChange)]) -> (Thread, Thread) {
    let (source, exporting, source_repo, origin) = exporter().await;
    let (_target, importing, target_repo) = importer(&origin).await;
    let (moving, holder, asked) = asking(&exporting, &source_repo).await;
    let selector = SpaceSelector::id(&moving.id);
    let (_, file) = super::moving::export_moving(&exporting, &selector, source.path()).await;

    for (number, change) in heard {
        (importing
            .spaces
            .apply_thread_change(&*importing, *number, holder.id.clone(), *change))
        .await
        .unwrap();
    }
    import(&importing, &target_repo, &file).await;
    let arrived = arrived(&importing, &moving.id, &asked).await;
    (asked, arrived)
}

#[tokio::test]
async fn a_holder_removed_while_the_thread_travelled_closes_it_where_it_arrives() {
    let (asked, arrived) = moved_after(&[(1, REMOVED)]).await;

    let cause = CloseCause::Removal;
    let resolution = arrived.resolution.as_ref().unwrap();
    assert_eq!(resolution.outcome, Outcome::Closed { cause });
    let mut expected = texts(&asked);
    let holder = arrived.holder.space().unwrap().label();
    let closing = format!("{holder} was removed, which closed the thread.");
    expected.push((Sender::Shoal, &closing));
    assert_eq!(texts(&arrived), expected);
}

#[tokio::test]
async fn a_holder_that_finished_while_the_thread_travelled_closes_it_for_completion() {
    let (_, arrived) = moved_after(&[(1, ThreadChange::Completed)]).await;

    let cause = CloseCause::Completion;
    let resolution = arrived.resolution.as_ref().unwrap();
    assert_eq!(resolution.outcome, Outcome::Closed { cause });
    let holder = arrived.holder.space().unwrap().label();
    let closing = format!("{holder} finished its work, which closed the thread.");
    assert_eq!(
        texts(&arrived).last(),
        Some(&(Sender::Shoal, closing.as_str()))
    );
}

#[tokio::test]
async fn a_holder_removed_and_restored_while_the_thread_travelled_leaves_it_as_it_was() {
    let (asked, arrived) = moved_after(&[(1, REMOVED), (2, ThreadChange::Restored)]).await;

    assert!(arrived.is_open());
    assert_eq!(texts(&arrived), texts(&asked));
}

#[tokio::test]
async fn a_holder_that_finished_and_was_removed_keeps_the_closing_of_its_completion() {
    let heard = [(1, ThreadChange::Completed), (2, REMOVED)];
    let (_, arrived) = moved_after(&heard).await;

    let cause = CloseCause::Completion;
    let resolution = arrived.resolution.as_ref().unwrap();
    assert_eq!(resolution.outcome, Outcome::Closed { cause });
    let holder = arrived.holder.space().unwrap().label();
    let closing = format!("{holder} finished its work, which closed the thread.");
    let shoal = (arrived.posts.iter()).filter(|post| post.sender == Sender::Shoal);
    assert_eq!(
        shoal
            .map(|post| post.post.text.as_str())
            .collect::<Vec<_>>(),
        [closing]
    );
}

#[tokio::test]
async fn a_removal_on_the_source_after_packing_reaches_the_thread_by_its_notice() {
    let (source, exporting, source_repo, origin) = exporter().await;
    let (_target, importing, target_repo) = importer(&origin).await;
    let (moving, holder, asked) = asking(&exporting, &source_repo).await;
    let selector = SpaceSelector::id(&moving.id);
    let (_, file) = super::moving::export_moving(&exporting, &selector, source.path()).await;

    (exporting.spaces.remove_selected(
        &*exporting,
        &SpaceSelector::id(&holder.id),
        UnsavedWork::All,
        InspectionPolicy::GitOnly,
    ))
    .await
    .unwrap();
    let number = shoal_hub::notices::carried::heard(&exporting.store.state(), &holder.id).through;
    assert!(number > 0, "the holder's removal issued no notice");
    let ticket = MoveTicket::from("ticket".to_owned());
    (exporting
        .spaces
        .end_moved_space(&*exporting, &selector, &ticket))
    .await
    .unwrap();
    (importing
        .spaces
        .apply_thread_change(&*importing, number, holder.id.clone(), REMOVED))
    .await
    .unwrap();
    import(&importing, &target_repo, &file).await;

    let arrived = arrived(&importing, &moving.id, &asked).await;
    let cause = CloseCause::Removal;
    let resolution = arrived.resolution.as_ref().unwrap();
    assert_eq!(resolution.outcome, Outcome::Closed { cause });
    assert_eq!(arrived.posts.len(), asked.posts.len() + 1);
}

async fn moved_after_its_holder_was_removed(heard: bool) -> (Thread, Thread) {
    let (source, exporting, source_repo, origin) = exporter().await;
    let (_target, importing, target_repo) = importer(&origin).await;
    let (moving, holder, asked) = asking(&exporting, &source_repo).await;
    (exporting.spaces.remove_selected(
        &*exporting,
        &SpaceSelector::id(&holder.id),
        UnsavedWork::All,
        InspectionPolicy::GitOnly,
    ))
    .await
    .unwrap();
    let closed = arrived(&exporting, &moving.id, &asked).await;
    let selector = SpaceSelector::id(&moving.id);
    let (_, file) = super::moving::export_moving(&exporting, &selector, source.path()).await;

    if heard {
        let number = shoal_hub::notices::carried::heard(&exporting.store.state(), &holder.id);
        (importing.spaces.apply_thread_change(
            &*importing,
            number.through,
            holder.id.clone(),
            REMOVED,
        ))
        .await
        .unwrap();
    }
    import(&importing, &target_repo, &file).await;
    (closed, arrived(&importing, &moving.id, &asked).await)
}

#[tokio::test]
async fn a_thread_its_holder_s_removal_closed_arrives_closed() {
    for heard in [false, true] {
        let (closed, arrived) = moved_after_its_holder_was_removed(heard).await;

        let cause = CloseCause::Removal;
        let resolution = arrived.resolution.as_ref().unwrap();
        assert_eq!(resolution.outcome, Outcome::Closed { cause }, "{heard}");
        assert_eq!(texts(&arrived), texts(&closed), "{heard}");
    }
}

async fn remove(manager: &Manager, space: &SpaceId) {
    (manager.spaces.remove_selected(
        manager,
        &SpaceSelector::id(space),
        UnsavedWork::All,
        InspectionPolicy::GitOnly,
    ))
    .await
    .unwrap();
}

#[tokio::test]
async fn a_removed_space_s_package_reopens_only_the_threads_its_removal_closed() {
    let (source, exporting, source_repo, origin) = exporter().await;
    let (_target, importing, target_repo) = importer(&origin).await;
    let (moving, _holder, asked) = asking(&exporting, &source_repo).await;
    let gone = (exporting.create_workspace(&source_repo.id, "gone".into(), None, None, None))
        .await
        .unwrap();
    let caller = caller_in(&SpaceSelector::id(&moving.id));
    let unanswered = (exporting.coordination.open_thread(
        &*exporting,
        &caller,
        ThreadOpening::named("Which port?"),
        Some(ThreadKind::Question),
        Some(&SpaceSelector::id(&gone.id)),
        &WrittenIn::HERE,
    ))
    .await
    .unwrap();
    remove(&exporting, &gone.id).await;
    let closed = arrived(&exporting, &moving.id, &unanswered).await;
    remove(&exporting, &moving.id).await;
    let file = source.path().join("removed.shoal");
    (exporting.spaces.export_removed_space(
        &*exporting,
        &SpaceSelector::id(&moving.id),
        file.clone(),
        &Carrying::Subtree,
    ))
    .await
    .unwrap();
    import(&importing, &target_repo, &std::fs::read(file).unwrap()).await;

    let reopened = arrived(&importing, &moving.id, &asked).await;
    assert!(reopened.is_open());
    assert_eq!(texts(&reopened), texts(&asked));
    let unanswered = arrived(&importing, &moving.id, &unanswered).await;
    let cause = CloseCause::Removal;
    let resolution = unanswered.resolution.as_ref().unwrap();
    assert_eq!(resolution.outcome, Outcome::Closed { cause });
    assert_eq!(texts(&unanswered), texts(&closed));
}

async fn removed_before_its_holder_moves(heard: bool) -> (Thread, Thread) {
    let (source, exporting, source_repo, origin) = exporter().await;
    let (_target, importing, target_repo) = importer(&origin).await;
    let (moving, holder, asked) = asking(&exporting, &source_repo).await;
    remove(&exporting, &moving.id).await;
    remove(&exporting, &holder.id).await;
    let file = source.path().join("removed.shoal");
    (exporting.spaces.export_removed_space(
        &*exporting,
        &SpaceSelector::id(&moving.id),
        file.clone(),
        &Carrying::Subtree,
    ))
    .await
    .unwrap();
    if heard {
        let number = shoal_hub::notices::carried::heard(&exporting.store.state(), &holder.id);
        (importing.spaces.apply_thread_change(
            &*importing,
            number.through,
            holder.id.clone(),
            REMOVED,
        ))
        .await
        .unwrap();
    }
    import(&importing, &target_repo, &std::fs::read(file).unwrap()).await;
    let arrived = arrived(&importing, &moving.id, &asked).await;
    (asked, arrived)
}

#[tokio::test]
async fn a_removed_space_s_thread_stays_closed_once_its_holder_is_removed_too() {
    for heard in [false, true] {
        let (asked, arrived) = removed_before_its_holder_moves(heard).await;

        let cause = CloseCause::Removal;
        let resolution = arrived.resolution.as_ref().unwrap();
        assert_eq!(resolution.outcome, Outcome::Closed { cause }, "{heard}");
        assert_eq!(texts(&arrived), texts(&asked), "{heard}");
    }
}

#[tokio::test]
async fn an_abandoned_move_leaves_its_threads_here_and_the_next_carries_them_once() {
    let (source, exporting, source_repo, origin) = exporter().await;
    let (_target, importing, target_repo) = importer(&origin).await;
    let (moving, _holder, asked) = asking(&exporting, &source_repo).await;
    let selector = SpaceSelector::id(&moving.id);
    let ticket = MoveTicket::from("ticket".to_owned());
    super::moving::export_moving(&exporting, &selector, source.path()).await;
    (exporting
        .spaces
        .abandon_move(&*exporting, &selector, "it stays here", &ticket))
    .await
    .unwrap();

    let replied = post(&exporting, &moving.id, &asked, "SQLite, for now").await;
    let again = tempfile::tempdir().unwrap();
    let (_, file) = super::moving::export_moving(&exporting, &selector, again.path()).await;
    import(&importing, &target_repo, &file).await;

    let arrived = arrived(&importing, &moving.id, &asked).await;
    assert!(arrived.is_open());
    assert_eq!(texts(&arrived), texts(&replied));
}
