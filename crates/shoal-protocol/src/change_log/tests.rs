use serde_json::Value;

use super::*;

/// A put of `body`, or a remove without one.
fn entry(body: Option<Value>) -> Entry {
    Entry {
        sequence: Sequence::new(1),
        at: UnixTime::from_seconds(1),
        class: EntryClass::State,
        kind: Some("spaces".into()),
        key: Some("worker".into()),
        space: None,
        thread: None,
        dictionary: None,
        compressed: false,
        block: None,
        body,
    }
}

#[test]
fn a_put_of_null_stays_apart_from_a_remove_on_the_wire() -> anyhow::Result<()> {
    for sent in [entry(Some(Value::Null)), entry(None)] {
        let wire = serde_json::to_string(&sent)?;
        let received: Entry = serde_json::from_str(&wire)?;
        assert_eq!(received, sent, "{wire}");
    }
    Ok(())
}
