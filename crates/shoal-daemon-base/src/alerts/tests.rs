use super::*;
use shoal_protocol::files::KeptCopy;

use crate::notifications;

/// A store in a temporary state directory.
async fn store() -> (tempfile::TempDir, crate::store::Store) {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("state.db");
    let store = shoal_store::test_support::unsynced_store_with(path, crate::migrations::TESTED)
        .await
        .unwrap();
    (temp, store)
}

/// A message to the user that attaches the copies at `paths`.
fn attaching(paths: &[&str]) -> NewAlert {
    NewAlert {
        attachments: paths.iter().map(PathBuf::from).collect(),
        ..NewAlert::shoal(AlertKind::Message, About::default(), "see".into())
    }
}

/// The copies the user's alert `id` attaches.
fn kept_attachments(state: &State, id: i64) -> Vec<PathBuf> {
    received(state, id, None).unwrap().attachments().to_vec()
}

/// A file another machine keeps.
fn relayed() -> SentFile {
    SentFile {
        id: 4,
        space: SpaceId::from("away"),
        name: "plan.md".into(),
        title: None,
        copy: KeptCopy::Elsewhere {
            machine: "desk".into(),
        },
    }
}

#[tokio::test]
async fn an_alert_keeps_its_copies_in_order_and_its_relayed_files_after_them() {
    let (_temp, store) = store().await;
    let (paths, alerts) = store
        .write(|tx| {
            let alert = NewAlert {
                relayed: vec![relayed()],
                ..attaching(&["/files/b.png", "/files/a.png"])
            };
            let id = insert(tx, None, &alert, false)?;
            let state = tx.state();
            Ok((
                kept_attachments(&state, id),
                shown(&tx.read(), every(&state))?,
            ))
        })
        .await
        .unwrap();
    assert_eq!(
        paths,
        [Path::new("/files/b.png"), Path::new("/files/a.png")]
    );
    // No space keeps a record of either copy here, so only the relayed
    // file is shown.
    let [alert] = alerts.as_slice() else {
        panic!("{alerts:?}");
    };
    assert_eq!(alert.files, [relayed()]);
}

#[tokio::test]
async fn an_alert_s_copies_and_deliveries_follow_its_new_number() {
    let (_temp, store) = store().await;
    let (moved, delivered) = store
        .write(|tx| {
            let alert = NewAlert {
                delivery: Some(DeliveryId::from("desk:3")),
                ..attaching(&["/files/a.png"])
            };
            let id = insert(tx, None, &alert, false)?;
            record_delivery(tx, &alert, id);
            numbering::renumber(tx, id, 40);
            let state = tx.state();
            Ok((kept_attachments(&state, 40), delivered(&state, &alert)))
        })
        .await
        .unwrap();
    assert_eq!(moved, [Path::new("/files/a.png")]);
    assert_eq!(delivered, Some(40));
}

#[tokio::test]
async fn a_delivery_goes_with_the_alert_that_stands_for_it() {
    let (_temp, store) = store().await;
    let alert = NewAlert {
        delivery: Some(DeliveryId::from("desk:3")),
        ..attaching(&[])
    };
    let recorded = alert.clone();
    store
        .write(move |tx| {
            let id = insert(tx, None, &recorded, false)?;
            record_delivery(tx, &recorded, id);
            Ok(())
        })
        .await
        .unwrap();
    let id = delivered(&store.state(), &alert).unwrap();
    store
        .write(move |tx| Ok(delete_for(tx, None, [id])))
        .await
        .unwrap();
    assert_eq!(delivered(&store.state(), &alert), None);
}

#[tokio::test]
async fn a_notification_repeats_only_with_the_same_copies_in_the_same_order() {
    let (_temp, store) = store().await;
    let ids = store
        .write(|tx| {
            let first = notifications::insert(tx, &attaching(&["/a", "/b"]))?.id;
            let reordered = notifications::insert(tx, &attaching(&["/b", "/a"]))?.id;
            let again = notifications::insert(tx, &attaching(&["/a", "/b"]))?;
            Ok([first, reordered, again.id, i64::from(again.new)])
        })
        .await
        .unwrap();
    let [first, reordered, again, new] = ids;
    assert_ne!(reordered, first);
    assert_eq!((again, new), (first, 0));
}

#[tokio::test]
async fn a_higher_number_seen_elsewhere_leaves_the_report_asleep() -> Result<()> {
    let (_temp, store) = store().await;
    store
        .write(|tx| {
            numbering::keep_spares(tx, &[5]);
            Ok(())
        })
        .await?;
    let mut watch = store.watch_records(reporting::interests());
    let waiting = shoal_store::test_support::watches::wait(&mut watch);
    store
        .write(|tx| {
            numbering::saw(tx, 20);
            Ok(())
        })
        .await?;
    assert_eq!(waiting.wakes(), 0);
    store
        .write(|tx| {
            assert_eq!(numbering::next(tx)?, Some(5));
            Ok(())
        })
        .await?;
    assert_eq!(waiting.wakes(), 1);
    Ok(())
}

/// A message the space `sender` sends.
fn sent_by(sender: &str) -> NewAlert {
    NewAlert {
        sender: shoal_protocol::alerts::Sender::Space,
        about: About {
            id: Some(SpaceId::from(sender)),
            ..About::default()
        },
        ..NewAlert::shoal(AlertKind::Message, About::default(), "done".into())
    }
}

#[tokio::test]
async fn forgetting_a_space_deletes_its_alerts_unless_the_user_or_a_restorable_space_keeps_them() {
    let (_temp, store) = store().await;
    let kept = store
        .write(|tx| {
            let [lead, work, gone] = ["lead", "work", "gone"].map(SpaceId::from);
            shoal_store::test_support::seeds::removal_record(tx, &gone, None);
            let alerts = [
                insert(tx, Some(&lead), &sent_by("work"), false)?,
                insert(tx, None, &sent_by("work"), true)?,
                insert(tx, Some(&work), &attaching(&[]), false)?,
                insert(tx, Some(&gone), &sent_by("work"), false)?,
                insert(tx, Some(&lead), &sent_by("gone"), false)?,
            ];
            forget_space(tx, &work);
            let state = tx.state();
            Ok(alerts.map(|id| get(&state, id).is_some()))
        })
        .await
        .unwrap();
    assert_eq!(kept, [false, true, false, true, true]);
}

#[tokio::test]
async fn an_alert_names_a_removed_recipient_by_its_id() {
    let (_temp, store) = store().await;
    let alerts = store
        .write(|tx| {
            insert(tx, Some(&SpaceId::from("gone")), &sent_by("work"), false)?;
            shown(&tx.read(), every(&tx.state()))
        })
        .await
        .unwrap();
    let recipients: Vec<_> = alerts.into_iter().map(|alert| alert.recipient).collect();
    let gone = AlertRecipient {
        number: None,
        id: SpaceId::from("gone"),
        name: None,
    };
    assert_eq!(recipients, [Some(gone)]);
}

#[tokio::test]
async fn an_alert_reads_its_references_in_its_recipients_numbering() {
    use shoal_protocol::references::{Mention, Mentioned};
    use shoal_protocol::test_support;
    use shoal_store::test_support::seeds;

    let (_temp, store) = store().await;
    let pr: shoal_selectors::Selector = "r1/pr42".parse().unwrap();
    let mention = Mention {
        written: "r1/pr42".into(),
        selector: pr.into(),
        entities: vec![Mentioned {
            selector: pr,
            numbers: Vec::new(),
            kind: pr.kind(),
            name: Some("Fix login".into()),
            state: Some("open".into()),
            url: None,
        }],
        total: 1,
    };
    let alerts = store
        .write(move |tx| {
            let checkout = Path::new("/repo");
            seeds::repository(tx, &test_support::repository("repo", checkout))?;
            let workspace = test_support::workspace("w", "repo", "fix", &checkout.join("w"));
            seeds::workspace(tx, &workspace)?;
            let alert = NewAlert {
                references: vec![mention],
                ..NewAlert::shoal(
                    AlertKind::Message,
                    About::default(),
                    "See [[r1/pr42]]".into(),
                )
            };
            insert(tx, Some(&workspace.id), &alert, false)?;
            insert(tx, None, &alert, false)?;
            shown(&tx.read(), every(&tx.state()))
        })
        .await
        .unwrap();
    let texts: Vec<String> = alerts.iter().map(Alert::text).collect();
    assert_eq!(
        texts,
        [
            "See pr42 (Fix login, open)",
            "See r1/pr42 (Fix login, open)"
        ]
    );
}

#[test]
fn an_alert_for_another_machine_renders_its_references_whole() {
    let alert = NewAlert {
        references: shoal_protocol::test_support::references::mentions(),
        ..NewAlert::shoal(AlertKind::Message, About::default(), "Ask [[s3]]".into())
    };
    assert_eq!(alert.whole_message(), "Ask s3 (parser, working)");
}

#[tokio::test]
async fn replacing_a_read_alert_keeps_only_the_new_copy_and_its_recipients() -> Result<()> {
    use shoal_protocol::alerts::AlertCopy;

    let (_temp, store) = store().await;
    let old = NewAlert {
        delivery: Some(DeliveryId::from("desk:1")),
        ..attaching(&[])
    };
    let recorded = old.clone();
    let number = store
        .write(move |tx| {
            let id = insert(tx, None, &recorded, false)?;
            record_delivery(tx, &recorded, id);
            mark_read(tx, None, marked(&tx.state(), id)?);
            Ok(id)
        })
        .await?;
    let copy = AlertCopy {
        number,
        delivery: DeliveryId::from("desk:2"),
        owner: "desk".into(),
    };
    let replacement = copy.clone();
    let previous = old.clone();
    let stale = store
        .write(move |tx| {
            let mut alert = attaching(&[]);
            let sharing::OpenedCopy::At(place) = sharing::open_copy(tx, &alert, &replacement)
            else {
                panic!("a read alert releases its number");
            };
            alert.joins = Some(place);
            insert(tx, Some(&"agent".into()), &alert, false)?;
            let state = tx.state();
            Ok((
                received(&state, number, None).is_some(),
                delivered(&state, &previous),
            ))
        })
        .await?;
    let state = store.state();
    assert_eq!(delivered(&state, &old), None);
    assert_eq!(
        sharing::copy_of(&state, &copy.delivery).map(|kept| kept.id),
        Some(number)
    );
    assert_eq!(stale, (false, None));
    assert!(
        !received(&state, number, Some(&"agent".into()))
            .unwrap()
            .read
    );
    assert!(received(&state, number, None).is_none());
    Ok(())
}
