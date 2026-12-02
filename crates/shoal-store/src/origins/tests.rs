use serde_json::json;
use shoal_protocol::sessions::{HostName, Origin};

use super::StoredOrigin;

/// A Rex block Shoal created, with a zmx session nested in it.
fn nested_block() -> Origin {
    let mut zmx = Origin::created(HostName::Zmx, "chat-b559".into());
    zmx.owned = false;
    zmx.instance = Some("16435:1795721037".into());
    Origin {
        group: Some("session:01a1".into()),
        data: [("bin_dir".to_owned(), "/usr/bin".to_owned())].into(),
        instance: Some("2".into()),
        nested: Some(Box::new(zmx)),
        ..Origin::created(HostName::Rex, "block:01a2".into())
    }
}

#[test]
fn a_kept_place_reads_back_as_it_was() -> anyhow::Result<()> {
    let kept = serde_json::to_value(StoredOrigin::of(&nested_block()))?;

    assert_eq!(
        kept,
        json!({
            "host": "rex", "group": "session:01a1", "place": "block:01a2",
            "data": {"bin_dir": "/usr/bin"}, "owned": true, "instance": "2",
            "nested": {"host": "zmx", "place": "chat-b559", "instance": "16435:1795721037"},
        })
    );
    let read: StoredOrigin = serde_json::from_value(kept)?;
    assert_eq!(read.origin(), nested_block());
    Ok(())
}
