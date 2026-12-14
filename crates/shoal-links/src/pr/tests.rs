use shoal_store::test_support::seeds;
use std::sync::Arc;

use shoal_forge_types::items::link::LinkKind;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    links::pr::{Registration, RegistrationKind},
    model::Relation,
};

use super::*;
use crate::follow_ups::FollowUp;
use crate::stand_in::{StandInRecords, ready_marks::Unmarked, service_over};

/// The links' service over a temporary store, with records that take every
/// link change.
async fn service(root: &std::path::Path) -> Arc<Links> {
    let store = shoal_store::test_support::unsynced_store_with(
        root.join("state.db"),
        crate::migrations::TESTED,
    )
    .await
    .unwrap();
    // Relinking a PR forgets the ready marks its space holds on it.
    let records = StandInRecords {
        ready_marks: Box::new(Unmarked),
        tree: Box::new(crate::stand_in::tree::Apart),
        ..StandInRecords::default()
    };
    service_over(root, store, "", records)
}

#[tokio::test]
async fn watching_a_related_pr_replaces_its_link_and_keeps_its_cursor() {
    let root = tempfile::tempdir().unwrap();
    let links = service(root.path()).await;
    let (id, url) = (
        SpaceId::from("workspace"),
        "https://github.com/team/repo/pull/2",
    );
    let service = links.clone();
    let recorded = (links.store)
        .write(move |tx| {
            seeds::ready_workspace(tx, "repo", id.as_str(), "watch")?;
            service.record(tx, &id, Relation::Related, LinkKind::Pr, url, None)?;
            let cursor = shoal_forge::updates::WatchRecord::default();
            crate::wait::cursor::save_cursor_record(tx, &id, url, &cursor)?;
            let watch = Registration {
                kind: RegistrationKind::Watch {
                    urls: vec![url.parse()?],
                    merged_head: None,
                },
                error: None,
            };
            let change = RegistrationChange::new(Origin::Existing, None, Some(watch), None);
            let follow_ups =
                service.record_change(tx, &id, change, &OwnAgents::new([id.clone()], []))?;
            let state = tx.state();
            let items = crate::records::items::of_space(&state, &id)?.len();
            let cursor = crate::wait::cursor::cursor_record(&state, &id, url);
            Ok((items, cursor.is_some(), follow_ups))
        })
        .await
        .unwrap();
    let started = FollowUp::StartWatches(SpaceId::from("workspace"), vec![url.parse().unwrap()]);
    let delivered = FollowUp::DeliverAssignment(SpaceId::from("workspace"), url.parse().unwrap());
    let follow_ups = FollowUps::wake(Wake::Cleanup).then(started).then(delivered);
    assert_eq!(recorded, (0, true, follow_ups));
}

#[tokio::test]
async fn relating_assigned_prs_keeps_their_titles_and_cursors() {
    let root = tempfile::tempdir().unwrap();
    let links = service(root.path()).await;
    let (id, url) = (
        SpaceId::from("workspace"),
        "https://github.com/team/repo/pull/8",
    );
    let service = links.clone();
    let (related, registered, cursors) = (links.store)
        .write(move |tx| {
            seeds::ready_workspace(tx, "repo", id.as_str(), "at-pr")?;
            let cursor = shoal_forge::updates::WatchRecord::default();
            crate::wait::cursor::save_cursor_record(tx, &id, url, &cursor)?;
            let watch = Registration {
                kind: RegistrationKind::Watch {
                    urls: vec![url.parse()?],
                    merged_head: None,
                },
                error: None,
            };
            let titled = Some((url.parse()?, "Fork's fix".to_owned()));
            let change = RegistrationChange::new(Origin::Existing, None, Some(watch), titled);
            drop(service.record_change(tx, &id, change, &OwnAgents::new([id.clone()], []))?);

            relate_assigned(&*service.records, tx, &id)?;
            let pending = crate::assignment::pending::items(&tx.state(), &id);
            assert!(pending.is_empty(), "{pending:?}");

            let state = tx.state();
            let related = crate::linked::recorded_items(&state, &id, Relation::Related)?;
            let cursor = crate::wait::cursor::cursor_record(&state, &id, url);
            Ok((related, registration(&state, &id)?, cursor.is_some()))
        })
        .await
        .unwrap();
    let related: Vec<_> = (related.iter())
        .map(|item| (item.url.url(), item.title.as_deref()))
        .collect();
    assert_eq!(related, [(url, Some("Fork's fix"))]);
    assert!(registered.is_none());
    assert!(cursors, "the PR keeps its cursor");
}

#[tokio::test]
async fn unwatching_removes_only_the_selected_pr() {
    let records = StandInRecords {
        ready_marks: Box::new(Unmarked),
        tree: Box::new(crate::stand_in::tree::Apart),
        ..StandInRecords::default()
    };
    let mut fixture = crate::stand_in::fixture::Fixture::over("", records).await;
    fixture.origin("https://github.com/team/repo.git");
    let id = fixture.workspace("workspace", "watch").await.id;
    let (recorded, links) = (id.clone(), &fixture.links);
    let watched = serde_json::json!({"urls": [
        "https://github.com/team/repo/pull/1", "https://github.com/team/repo/pull/2"]});
    let watch = move |tx: &shoal_store::Write<'_>| record::put_json(tx, &recorded, watched);
    fixture.store.write(watch).await.unwrap();
    let selector = shoal_protocol::space_names::SpaceSelector::id(&id);
    let unwatch = |url: &str| {
        let action = Action::Unwatch {
            url: url.parse().unwrap(),
        };
        links.set_pr(&fixture.daemon, &selector, action)
    };
    assert!(
        unwatch("https://github.com/team/repo/pull/3")
            .await
            .is_err()
    );
    unwatch("https://github.com/team/repo/pull/1")
        .await
        .unwrap();
    let registered = links.pr_registration(&id).unwrap().unwrap();
    assert!(
        matches!(registered.kind, RegistrationKind::Watch { urls, .. }
            if urls.iter().map(|url| url.url()).eq(["https://github.com/team/repo/pull/2"]))
    );
    unwatch("2").await.unwrap();
    assert!(links.pr_registration(&id).unwrap().is_none());
}

#[tokio::test]
async fn a_chat_removed_before_its_pr_link_is_written_keeps_none() {
    let root = tempfile::tempdir().unwrap();
    let links = service(root.path()).await;
    let url = "https://forge.example/team/repo/pulls/8";
    let watch = Registration {
        kind: RegistrationKind::Watch {
            urls: vec![url.parse().unwrap()],
            merged_head: None,
        },
        error: None,
    };
    let change = RegistrationChange::new(Origin::Existing, None, Some(watch), None);
    // The chat's removal, which deletes its registration, ran first.
    let removed = SpaceId::from("removed-chat");
    let (service, id) = (links.clone(), removed.clone());
    let refused = (links.store)
        .write(move |tx| service.record_change(tx, &id, change, &OwnAgents::new([id.clone()], [])))
        .await;
    assert!(refused.is_err());
    assert!(links.pr_registration(&removed).unwrap().is_none());
}
