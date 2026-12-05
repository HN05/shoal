use super::*;
use crate::test_kinds::{Note, Notes};

#[test]
fn a_key_of_parts_keeps_each_part_apart() {
    assert_ne!(Key::of(&["a/b", "c"]), Key::of(&["a", "b/c"]));
    assert_ne!(Key::of(&["a\",\"b"]), Key::of(&["a", "b"]));
    assert_eq!(Key::of(&["a", "b"]).as_str(), r#"["a","b"]"#);
}

#[test]
fn a_kind_reads_back_the_record_it_encodes_with_its_keys() -> anyhow::Result<()> {
    let info = Notes::info();
    let note = Note {
        tag: Some("t".into()),
        text: "x".into(),
        ..Note::new("a")
    };
    let stored: Stored = Arc::new(note.clone());
    let decoded = info.decode(&info.encode(&stored)?)?;
    assert_eq!(typed::<Notes>(&decoded), &note);
    assert_eq!(info.key(&decoded), Key::from("a"));
    let keys = info.keys(&decoded);
    assert_eq!(keys.unique, [Some(Key::from("t"))]);
    assert_eq!(keys.indexes, [Some(Key::from("x"))]);
    assert_eq!(keys.references, [None]);
    assert_eq!(info.state(&decoded), Some("open"));
    Ok(())
}
