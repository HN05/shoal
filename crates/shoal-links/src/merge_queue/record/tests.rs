use super::*;

fn stored(landing: bool) -> StoredRecord {
    StoredRecord {
        record: TipRecord {
            tip: CommitId::from("a".repeat(40)),
            base: CommitId::from("b".repeat(40)),
            method: MergeMethod::Squash,
            after: Some(RunNumber::new(65651)),
            prs: vec![
                RecordedPr {
                    number: 12,
                    head: CommitId::from("c".repeat(40)),
                    last: CommitId::from("d".repeat(40)),
                    message: "Fix the parser (#12)\n\nIt read \"a b\" as two words.".to_owned(),
                },
                RecordedPr {
                    number: 7,
                    head: CommitId::from("e".repeat(40)),
                    last: CommitId::from("a".repeat(40)),
                    message: "Add a flag (#7)".to_owned(),
                },
            ],
        },
        landing,
    }
}

#[test]
fn a_record_reads_back_as_written() {
    let mut first = stored(false);
    first.record.after = None;
    for stored in [stored(false), stored(true), first] {
        let parsed = StoredRecord::parse(stored.record.tip.clone(), &stored.message());
        assert_eq!(parsed.unwrap(), stored);
    }
}

#[test]
fn a_landing_record_differs_from_the_record_it_lands() {
    assert_ne!(stored(false).message(), stored(true).message());
}

#[test]
fn a_record_without_its_title_or_with_an_unknown_field_is_refused() {
    let tip = CommitId::from("a".repeat(40));
    let message = stored(false).message();
    let refusals = [
        message.replacen(TITLE, "Some commit", 1),
        message.replacen("method squash", "method octopus", 1),
        message.replacen("method squash", "method merge", 1),
        format!("{message}author someone\n"),
        message.replacen("after 65651", "after all", 1),
        message.replacen("landing no\n", "", 1),
        format!("{message}base {}\n", "f".repeat(40)),
        format!("{message}pr 3 {} {}\n", "c".repeat(40), "d".repeat(40)),
    ];
    for refused in refusals {
        assert!(
            StoredRecord::parse(tip.clone(), &refused).is_err(),
            "{refused}"
        );
    }
}
