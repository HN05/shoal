use super::*;

/// Ready marks as their records keep them: a space's own, and a PR's and
/// an issue's.
pub(super) fn marks() -> Vec<StoredMark> {
    let marks = serde_json::json!([
        {"space_id": "work", "created_at": 1},
        {"space_id": "work", "url": "https://forge.example/o/r/pulls/1", "kind": "pr",
            "created_at": 2},
        {"space_id": "chat", "url": "https://forge.example/o/r/issues/2", "kind": "issue",
            "created_at": 3},
    ]);
    serde_json::from_value(marks).unwrap()
}

shoal_store::stored_record! {
    /// What core's space_review table keeps of a mark beside its space,
    /// item and kind. No code reads it since the marks moved into records:
    /// core keeps the table, which the spaces' migration reads, until the
    /// floor passes that migration.
    MarkRecord(Record) in space_review.record;
    samples = vec![Record { created_at: UnixTime::from_seconds(1) }];
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Record {
    created_at: UnixTime,
}

fn ready(url: Option<&str>, created_at: i64) -> ReviewMark {
    ReviewMark {
        kind: None,
        url: url.map(|url| url.parse().unwrap()),
        created_at: UnixTime::from_seconds(created_at),
        warnings: Vec::new(),
    }
}

#[test]
fn marks_list_oldest_first_then_by_item() {
    let second = "https://forge.example/o/r/pulls/2";
    let first = "https://forge.example/o/r/pulls/1";
    let listed = oldest_first(vec![
        ready(Some(second), 2),
        ready(None, 3),
        ready(Some(first), 2),
    ]);
    let urls: Vec<_> = listed
        .iter()
        .map(|mark| mark.url.as_ref().map(ToString::to_string))
        .collect();
    assert_eq!(
        urls,
        [Some(first.to_owned()), Some(second.to_owned()), None]
    );
}

#[test]
fn each_mark_and_its_withdrawal_reach_the_space_s_journal() -> anyhow::Result<()> {
    use shoal_store::test_support::{journal, seeds, write_with};
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED)?;
    let id = SpaceId::from("work");
    shoal_store::test_support::seeded(&mut db, |tx| seeds::bare_space(tx, &id))?;
    let url: ItemRef = "https://forge.example/o/r/pulls/1".parse()?;
    // The same mark made again journals again.
    for _ in 0..2 {
        let tx = write_with(&mut db, crate::migrations::TESTED)?;
        mark(
            &tx,
            &id,
            Some(&url),
            Some(ItemKind::Pr),
            UnixTime::from_seconds(1),
        )?;
        tx.commit()?;
    }
    let tx = write_with(&mut db, crate::migrations::TESTED)?;
    delete(&tx, &id, &[url.url().to_owned()]);
    tx.commit()?;
    let events: Vec<serde_json::Value> = (journal::entries(&db)?.iter())
        .filter_map(|entry| entry.space_event())
        .map(serde_json::to_value)
        .collect::<serde_json::Result<_>>()?;
    let review = serde_json::json!({"kind": "pr", "url": url.url()});
    let marks: Vec<_> = (events.iter())
        .filter(|event| {
            event["kind"]
                .as_str()
                .is_some_and(|kind| kind.starts_with("review_"))
        })
        .map(|event| (event["kind"].clone(), event["review"].clone()))
        .collect();
    assert_eq!(
        marks,
        [
            (serde_json::json!("review_ready"), review.clone()),
            (serde_json::json!("review_ready"), review.clone()),
            (serde_json::json!("review_cleared"), review),
        ]
    );
    Ok(())
}

#[test]
fn a_mark_names_both_an_items_url_and_kind_or_neither() {
    let mark = |item: serde_json::Value| {
        let mut json = serde_json::json!({"space_id": "work", "created_at": 1});
        json.as_object_mut()
            .unwrap()
            .extend(item.as_object().unwrap().clone());
        serde_json::from_value::<StoredMark>(json)
    };
    let url = "https://forge.example/o/r/pulls/1";
    assert!(mark(serde_json::json!({})).is_ok());
    assert!(mark(serde_json::json!({"url": url, "kind": "pr"})).is_ok());
    assert!(mark(serde_json::json!({"url": url})).is_err());
    assert!(mark(serde_json::json!({"kind": "pr"})).is_err());
}
