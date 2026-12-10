use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::*;

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Kind {
    Issue,
    Pr,
}

#[derive(Serialize, Deserialize, JsonSchema)]
struct Item {
    name: String,
    kind: Kind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    note: Option<String>,
}

mod changed {
    use super::*;

    #[derive(Serialize, Deserialize, JsonSchema)]
    #[serde(rename_all = "snake_case")]
    pub enum Kind {
        Issue,
        #[serde(rename = "pull")]
        Pr,
    }

    #[derive(Serialize, Deserialize, JsonSchema)]
    pub struct Item {
        pub name: String,
        pub kind: Kind,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub note: Option<String>,
    }

    /// [`super::Item`] under another doc comment.
    #[derive(Serialize, Deserialize, JsonSchema)]
    #[schemars(rename = "Item")]
    pub struct Documented {
        /// What the item is called.
        pub name: String,
        pub kind: super::Kind,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub note: Option<String>,
    }

    #[derive(Serialize, Deserialize, JsonSchema)]
    #[schemars(rename = "Item")]
    pub struct Renamed {
        pub title: String,
        pub kind: super::Kind,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub note: Option<String>,
    }
}

fn item(kind: Kind, note: Option<&str>) -> Item {
    Item {
        name: "first".into(),
        kind,
        note: note.map(Into::into),
    }
}

fn covering() -> [Item; 2] {
    [item(Kind::Issue, Some("seen")), item(Kind::Pr, None)]
}

fn pins(dir: &Path, write: bool) -> Pins {
    Pins {
        dir: dir.to_owned(),
        write,
    }
}

fn pinned() -> Result<tempfile::TempDir> {
    let dir = tempfile::tempdir()?;
    pins(dir.path(), true).check("items/item", &covering())?;
    Ok(dir)
}

fn failure<T: JsonSchema + Serialize + DeserializeOwned>(dir: &Path, samples: &[T]) -> String {
    match pins(dir, false).check("items/item", samples) {
        Ok(()) => panic!("the pin passed"),
        Err(error) => format!("{error:#}"),
    }
}

#[test]
fn writing_replaces_pins_of_another_shape_with_what_then_passes() -> Result<()> {
    let dir = pinned()?;
    let changed = [
        changed::Item {
            name: "first".into(),
            kind: changed::Kind::Issue,
            note: Some("seen".into()),
        },
        changed::Item {
            name: "second".into(),
            kind: changed::Kind::Pr,
            note: None,
        },
    ];
    pins(dir.path(), true).check("items/item", &changed)?;
    pins(dir.path(), false).check("items/item", &changed)?;
    let samples = fs::read_to_string(dir.path().join("items/item.samples.json"))?;
    assert!(samples.contains("\"pull\""), "{samples}");
    Ok(())
}

#[test]
fn another_doc_comment_keeps_the_pin() -> Result<()> {
    let dir = pinned()?;
    let documented = covering().map(|item| changed::Documented {
        name: item.name,
        kind: item.kind,
        note: item.note,
    });
    pins(dir.path(), false).check("items/item", &documented)
}

#[test]
fn a_renamed_field_fails_at_its_schema() -> Result<()> {
    let dir = pinned()?;
    let renamed = [Kind::Issue, Kind::Pr].map(|kind| changed::Renamed {
        title: "first".into(),
        note: matches!(kind, Kind::Issue).then(|| "seen".into()),
        kind,
    });
    let error = failure(dir.path(), &renamed);
    assert!(
        error.contains("item.schema.json differs at `/properties/name`"),
        "{error}"
    );
    assert!(error.contains(WRITE_PINS), "{error}");
    Ok(())
}

#[test]
fn a_renamed_variant_fails_at_its_schema() -> Result<()> {
    let dir = pinned()?;
    let changed = [changed::Kind::Issue, changed::Kind::Pr].map(|kind| changed::Item {
        name: "first".into(),
        note: matches!(kind, changed::Kind::Issue).then(|| "seen".into()),
        kind,
    });
    let error = failure(dir.path(), &changed);
    assert!(
        error.contains("item.schema.json differs at `/$defs/Kind/enum/1`"),
        "{error}"
    );
    Ok(())
}

#[test]
fn a_variant_no_sample_takes_fails_by_its_value() -> Result<()> {
    let dir = pinned()?;
    let error = failure(
        dir.path(),
        &[item(Kind::Issue, Some("seen")), item(Kind::Issue, None)],
    );
    assert!(error.contains("#/$defs/Kind: the value \"pr\""), "{error}");
    Ok(())
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Target {
    Space(String),
    Pr(u64),
}

#[test]
fn a_variant_with_data_no_sample_takes_fails_by_its_branch() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let error = failure(dir.path(), &[Target::Space("api".into())]);
    assert!(error.contains("#/oneOf/1: the branch with `pr`"), "{error}");
    assert!(!error.contains("`space`"), "{error}");
    Ok(())
}

#[test]
fn an_optional_field_every_sample_gives_fails_as_never_absent() -> Result<()> {
    let dir = pinned()?;
    let error = failure(
        dir.path(),
        &[
            item(Kind::Issue, Some("seen")),
            item(Kind::Pr, Some("seen")),
        ],
    );
    assert!(error.contains("#: `note` absent"), "{error}");
    assert!(!error.contains("`note` present"), "{error}");
    Ok(())
}

shoal_states::open_enum! {
    Outcome {
        Deleted => "deleted",
        Kept => "kept",
    }
}

#[test]
fn an_open_enum_needs_a_sample_of_another_name() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let error = failure(dir.path(), &[Outcome::Deleted, Outcome::Kept]);
    assert!(
        error.contains("#/anyOf/1: the branch of type \"string\""),
        "{error}"
    );
    let unknown = Outcome::Unknown("archived".into());
    pins(dir.path(), true).check("outcome", &[Outcome::Deleted, Outcome::Kept, unknown])
}

#[derive(Serialize, Deserialize, JsonSchema)]
struct Lossy {
    #[serde(skip_deserializing)]
    count: u32,
}

#[test]
fn a_sample_that_reads_back_as_other_json_fails() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let error = failure(dir.path(), &[Lossy { count: 2 }]);
    assert!(
        error.contains("sample 0 reads back as other JSON"),
        "{error}"
    );
    Ok(())
}

#[derive(Serialize, Deserialize, JsonSchema, Default, PartialEq)]
#[serde(rename_all = "snake_case")]
enum Reach {
    #[default]
    Sole,
    Shared,
}

#[derive(Serialize, Deserialize, JsonSchema)]
struct Claimed {
    #[serde(default, skip_serializing_if = "is_sole")]
    #[schemars(extend("default" = "sole"))]
    reach: Reach,
}

fn is_sole(reach: &Reach) -> bool {
    *reach == Reach::Sole
}

#[test]
fn a_default_serde_leaves_out_counts_as_taken_where_a_sample_omits_it() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let samples = [
        Claimed {
            reach: Reach::Shared,
        },
        Claimed { reach: Reach::Sole },
    ];
    pins(dir.path(), true).check("claimed", &samples)?;
    let error = failure(
        dir.path(),
        &[Claimed {
            reach: Reach::Shared,
        }],
    );
    assert!(error.contains("`reach` absent"), "{error}");
    Ok(())
}

#[test]
fn golden_text_sorts_every_objects_keys() {
    let value = serde_json::json!({"b": [{"z": 1, "a": 2}], "a": null});
    let text = golden_text(&value).unwrap();
    let keys: Vec<&str> = (text.lines())
        .filter_map(|line| line.trim().strip_prefix('"')?.split('"').next())
        .collect();
    assert_eq!(keys, ["a", "b", "a", "z"], "{text}");
}
