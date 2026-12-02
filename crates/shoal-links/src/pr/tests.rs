use shoal_store::test_support::seeds;
use std::sync::Arc;

use shoal_forge_types::items::link::LinkKind;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    links::pr::{Registration, RegistrationKind},
    model::Relation,
};

use super::*;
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
            tx.execute(
                "INSERT INTO pr_activity(space_id,url,record) VALUES (?1,?2,'{}')",
                rusqlite::params![id, url],
            )?;
            let watch = Registration {
                kind: RegistrationKind::Watch {
                    urls: vec![url.parse()?],
                    merged_head: None,
                },
                error: None,
            };
            let change = RegistrationChange::new(None, Some(watch), None);
            let follow_ups = service.record_change(tx, &id, change)?;
            let count = |table: &str| -> rusqlite::Result<i64> {
                let query = format!("SELECT COUNT(*) FROM {table} WHERE space_id=?1");
                tx.query_row(&query, [&id], |row| row.get(0))
            };
            Ok((count("space_items")?, count("pr_activity")?, follow_ups))
        })
        .await
        .unwrap();
    let started = FollowUp::StartWatches(SpaceId::from("workspace"), vec![url.parse().unwrap()]);
    let follow_ups = FollowUps::wake(Wake::Cleanup).then(started);
    assert_eq!(recorded, (0, 1, follow_ups));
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
            tx.execute(
                "INSERT INTO pr_activity(space_id,url,record) VALUES (?1,?2,'{}')",
                rusqlite::params![id, url],
            )?;
            let watch = Registration {
                kind: RegistrationKind::Watch {
                    urls: vec![url.parse()?],
                    merged_head: None,
                },
                error: None,
            };
            let titled = Some((url.parse()?, "Fork's fix".to_owned()));
            let change = RegistrationChange::new(None, Some(watch), titled);
            drop(service.record_change(tx, &id, change)?);

            relate_assigned(&*service.records, tx, &id)?;

            let count = |table: &str| -> rusqlite::Result<i64> {
                let query = format!("SELECT COUNT(*) FROM {table} WHERE space_id=?1");
                tx.query_row(&query, [&id], |row| row.get(0))
            };
            let related = crate::linked::recorded_items(tx, &id, Relation::Related)?;
            Ok((related, registration(tx, &id)?, count("pr_activity")?))
        })
        .await
        .unwrap();
    let related: Vec<_> = (related.iter())
        .map(|item| (item.url.url(), item.title.as_deref()))
        .collect();
    assert_eq!(related, [(url, Some("Fork's fix"))]);
    assert!(registered.is_none());
    assert_eq!(cursors, 1);
}
