use super::*;

fn number() -> ItemNumber {
    ItemNumber {
        space: 3.into(),
        item: 2,
    }
}

#[test]
fn each_kind_names_the_number_with_its_own_selector() {
    assert_eq!(number().thread().to_string(), "s3/t2");
    assert_eq!(number().approval().to_string(), "s3/ap2");
}

#[test]
fn a_position_of_one_kind_takes_its_selector_or_its_own_number() {
    let parse = |text| ItemKind::Approval.parse(text).unwrap();
    assert_eq!(parse("s3/ap2"), (Some(3.into()), 2));
    assert_eq!(parse("ap2"), (None, 2));
    assert_eq!(parse("2"), (None, 2));
}

#[test]
fn the_other_kind_and_the_old_form_are_refused() {
    for invalid in ["s3/t2", "3.2", "", "s3/ap0", "space3/ap2"] {
        assert!(ItemKind::Approval.parse(invalid).is_err(), "{invalid}");
    }
}

#[test]
fn an_own_number_needs_the_callers_space() {
    let resolved = ItemKind::Thread.resolve(None, 2, Some(4.into())).unwrap();
    assert_eq!(resolved.thread().to_string(), "s4/t2");
    let refused = ItemKind::Thread.resolve(None, 2, None).unwrap_err();
    let refused = format!("{refused:#}");
    assert!(refused.contains("s3/t2"), "{refused}");
}

#[derive(Serialize)]
struct Record {
    #[serde(flatten, serialize_with = "as_approval::serialize")]
    number: ItemNumber,
}

#[test]
fn records_carry_both_numbers_and_their_selector() {
    let json = serde_json::to_value(Record { number: number() }).unwrap();
    assert_eq!(
        json,
        serde_json::json!({"space_number": 3, "item": 2, "selector": "s3/ap2"})
    );
    assert_eq!(
        serde_json::from_value::<ItemNumber>(json).unwrap(),
        number()
    );
}

#[test]
fn the_other_kind_names_its_command() {
    let approval = ItemKind::Approval.misdirected(number());
    assert!(approval.contains("shoal approvals s3/ap2"), "{approval}");
    let thread = ItemKind::Thread.misdirected(number());
    assert!(thread.contains("shoal view s3/t2"), "{thread}");
}

#[test]
fn a_number_alone_keeps_the_text_the_store_holds() {
    let json = serde_json::to_value(number()).unwrap();
    assert_eq!(
        json,
        serde_json::json!({"space_number": 3, "item": 2, "number": "3.2"})
    );
}
