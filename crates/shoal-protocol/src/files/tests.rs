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

fn names(names: &[&str]) -> Vec<String> {
    names.iter().map(ToString::to_string).collect()
}

#[test]
fn nothing_named_selects_every_file() {
    let files = [file(1, "results.md"), file(2, "times.tsv")];
    assert_eq!(ids(&selected(&files, &[], &[]).unwrap()), [1, 2]);
}

#[test]
fn files_are_selected_by_name_and_record_id_in_listing_order() {
    let files = [
        file(1, "results.md"),
        file(2, "times.tsv"),
        file(3, "notes"),
    ];
    let picked = selected(&files, &names(&["results.md"]), &[3]).unwrap();
    assert_eq!(ids(&picked), [1, 3]);
}

#[test]
fn a_name_selects_every_file_of_that_name() {
    let files = [file(1, "results.md"), file(2, "results.md")];
    let picked = selected(&files, &names(&["results.md"]), &[]).unwrap();
    assert_eq!(ids(&picked), [1, 2]);
}

#[test]
fn a_name_or_id_that_selects_no_file_is_refused() {
    let files = [file(1, "results.md")];
    let error = selected(&files, &names(&["results.md", "times.tsv"]), &[9]).unwrap_err();
    let error = error.to_string();
    assert!(error.contains("times.tsv, number 9"), "{error}");
}

fn sent(name: &str, copy: KeptCopy) -> SentFile {
    SentFile {
        id: 7,
        space: "64bf885f".into(),
        name: name.into(),
        title: None,
        copy,
    }
}

#[test]
fn a_file_kept_here_shows_its_path() {
    let copy = KeptCopy::Here {
        path: "/repo/.attachments/results.md".into(),
    };
    assert_eq!(
        sent("results.md", copy).shown(),
        "/repo/.attachments/results.md"
    );
}

#[test]
fn a_file_kept_elsewhere_shows_how_to_copy_it_here_by_its_record() {
    let fedora = KeptCopy::Elsewhere {
        machine: "fedora".into(),
    };
    // By its record, so neither a name like an option nor one that two
    // files share changes the command.
    assert_eq!(
        sent("--force", fedora).shown(),
        "--force on machine fedora (shoal files cp 64bf885f --id 7)"
    );
}
