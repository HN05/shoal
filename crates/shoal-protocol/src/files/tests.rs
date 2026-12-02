use super::*;

fn file(id: i64, name: &str) -> AttachedFile {
    AttachedFile {
        id,
        space: AttachedTo {
            id: "w".into(),
            name: "audit".into(),
            kind: crate::model::SpaceKind::Workspace,
        },
        source: FileSource::Result,
        name: name.into(),
        title: None,
        copy: KeptCopy::Elsewhere {
            machine: "fedora".into(),
        },
        bytes: 1,
        created_at: crate::time::UnixTime::from_seconds(0),
        attached_by: Attacher::User,
        session: None,
        expires_at: None,
    }
}

fn ids(selected: &[&AttachedFile]) -> Vec<i64> {
    selected.iter().map(|file| file.id).collect()
}

fn wanted(names: &[&str]) -> Vec<String> {
    names.iter().map(ToString::to_string).collect()
}

#[test]
fn nothing_wanted_selects_every_file() {
    let files = [file(1, "results.md"), file(2, "times.tsv")];
    assert_eq!(ids(&selected(&files, &[]).unwrap()), [1, 2]);
}

#[test]
fn a_file_is_selected_by_its_name_or_record_id_in_listing_order() {
    let files = [
        file(1, "results.md"),
        file(2, "times.tsv"),
        file(3, "notes"),
    ];
    let picked = selected(&files, &wanted(&["3", "results.md"])).unwrap();
    assert_eq!(ids(&picked), [1, 3]);
}

#[test]
fn a_name_that_is_a_number_selects_by_name_first() {
    let files = [file(1, "2"), file(2, "times.tsv")];
    assert_eq!(ids(&selected(&files, &wanted(&["2"])).unwrap()), [1]);
}

#[test]
fn a_name_selects_every_file_of_that_name() {
    let files = [file(1, "results.md"), file(2, "results.md")];
    let picked = selected(&files, &wanted(&["results.md"])).unwrap();
    assert_eq!(ids(&picked), [1, 2]);
}

#[test]
fn what_selects_no_file_is_refused_by_name() {
    let files = [file(1, "results.md")];
    let error = selected(&files, &wanted(&["results.md", "times.tsv", "9"])).unwrap_err();
    let error = error.to_string();
    assert!(error.contains("times.tsv, 9"), "{error}");
}
