use std::path::{Path, PathBuf};

use shoal_protocol::transcripts::{Found, SessionFiles};

use super::listed;

/// A session's files, in `/sessions`, listed under `files`.
fn found(files: &[&str]) -> Option<Found> {
    Some(Found {
        directory: "/sessions".into(),
        files: SessionFiles {
            transcript: None,
            files: files.iter().map(PathBuf::from).collect(),
        },
    })
}

#[test]
fn a_listed_file_of_the_session_is_found_in_its_directory() {
    let path = listed(found(&["p/s.jsonl", "p/s/a.txt"]), Path::new("p/s/a.txt"));
    assert_eq!(path, Some("/sessions/p/s/a.txt".into()));
}

#[test]
fn a_file_the_session_does_not_list_is_not_found() {
    let found = || found(&["p/s.jsonl"]);
    assert_eq!(listed(found(), Path::new("p/other.jsonl")), None);
    assert_eq!(listed(found(), Path::new("p/../p/s.jsonl")), None);
    assert_eq!(listed(found(), Path::new("/sessions/p/s.jsonl")), None);
}

#[test]
fn no_file_is_found_of_a_session_whose_files_are_not_there() {
    assert_eq!(listed(None, Path::new("p/s.jsonl")), None);
    assert_eq!(listed(found(&[]), Path::new("p/s.jsonl")), None);
}
