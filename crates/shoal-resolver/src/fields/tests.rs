use shoal_protocol::entities::Page;
use shoal_selectors::Value;

use super::*;
use crate::stand_in::stand_in;

async fn rows(texts: &[&str]) -> FieldRows {
    rows_as(Caller::root(), texts).await.unwrap()
}

async fn rows_as(caller: &Caller, texts: &[&str]) -> Result<FieldRows> {
    let mut daemon = stand_in();
    daemon.machines[0].memory_free = Some(1 << 30);
    let paths: Vec<Path> = (texts.iter())
        .flat_map(|text| Path::parse_all(text).unwrap())
        .collect();
    field_rows(&daemon, caller, None, &paths, &Page::default()).await
}

/// Each row's selector with its fields, as `m1 name=m-one`.
fn shown(rows: &FieldRows) -> Vec<String> {
    let field = |field: &Field| match &field.value {
        Some(Value::Text(text)) => format!("{}={text}", field.property),
        Some(value) => format!("{}={value}", field.property),
        None => format!("{}=-", field.property),
    };
    (rows.rows.iter())
        .map(|row| {
            let fields: Vec<String> = row.fields.iter().map(field).collect();
            format!("{} {}", row.selector, fields.join(" "))
        })
        .collect()
}

#[tokio::test]
async fn the_fields_of_several_paths_join_on_each_entity_they_reach() {
    let rows = rows(&["m/name", "m1/memory/free"]).await;
    assert_eq!(
        shown(&rows),
        ["m2 name=m-two", "m1 name=m-one memory/free=1GiB"]
    );
}

#[tokio::test]
async fn an_entity_reached_by_several_routes_is_one_row() {
    let rows = rows(&["m1/s/name,state", "s3/name"]).await;
    assert_eq!(
        shown(&rows),
        ["s6 name=six state=blocked", "s3 name=three state=working"]
    );
    assert_eq!(rows.total, 2);
}

#[tokio::test]
async fn a_property_an_entity_does_not_record_has_no_value() {
    let rows = rows(&["m2/memory/free", "s3/mode"]).await;
    assert_eq!(shown(&rows), ["s3 mode=-", "m2 memory/free=-"]);
}

#[tokio::test]
async fn paths_that_reach_nothing_answer_with_no_rows() {
    let rows = rows(&["s[priority>100]/name"]).await;
    assert_eq!((rows.rows.len(), rows.total), (0, 0));
}

#[tokio::test]
async fn a_scoped_caller_reads_no_property_of_a_space_it_does_not_read() {
    let caller = Caller::of_space(SpaceId::from("three".to_owned()));
    let refused = rows_as(&caller, &["s4/name"]).await.unwrap_err();
    assert!(
        format!("{refused:#}").contains("s4 is not a space you read"),
        "{refused:#}"
    );
    for texts in [&["m1/s/name"][..], &["s[priority>0]/name"]] {
        let rows = rows_as(&caller, texts).await.unwrap();
        let shown = shown(&rows);
        assert!(shown.contains(&"s3 name=three".to_owned()), "{shown:?}");
        assert!(!shown.iter().any(|row| row.starts_with("s4 ")), "{shown:?}");
    }
}
