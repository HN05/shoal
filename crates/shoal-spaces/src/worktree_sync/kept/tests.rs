use super::*;

const REFERENCE: &str = "refs/shoal/kept/files/w/1";

fn files(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

#[test]
fn a_kept_save_comes_with_how_to_restore_it() {
    let message = message(Lost::HomeChanged, "w8", (&files(&["a.rs"]), &[]), REFERENCE);

    assert_eq!(
        message,
        "The home of w8 changed a.rs before this machine's saves reached it. Shoal replaces the files with the home's content unless a file or directory blocks the path. Shoal kept the saves in refs/shoal/kept/files/w/1. Restore a file with `git restore --source=refs/shoal/kept/files/w/1 -- <file>`."
    );
}

#[test]
fn a_kept_deletion_is_restored_by_deleting_the_file() {
    let (kept, deleted) = (files(&["a.rs", "b.rs"]), files(&["b.rs"]));

    let message = message(Lost::ReadOnly, "w8", (&kept, &deleted), REFERENCE);

    assert!(
        message.starts_with(
            "w8 is read-only on this machine, so its saves to a.rs, b.rs did not sync."
        ),
        "{message}"
    );
    assert!(message.ends_with(" The ref lacks the files the saves deleted: b.rs. Delete such a file to restore its save."), "{message}");
}

#[test]
fn many_kept_files_are_named_in_part() {
    let kept: Vec<String> = (1..=12).map(|number| format!("f{number}")).collect();

    let message = message(Lost::HomeChanged, "w8", (&kept, &[]), REFERENCE);

    assert!(
        message.starts_with(
            "The home of w8 changed f1, f2, f3, f4, f5, f6, f7, f8, f9, f10 and 2 more before"
        ),
        "{message}"
    );
    assert!(
        message.ends_with(" `git log -1 refs/shoal/kept/files/w/1` lists every file."),
        "{message}"
    );
}
