use std::{fs, path::PathBuf};

use super::*;
use crate::test_support::{git, reftable_repository, repository, repository_with};

const PARSER: &str =
    "fn parse() {\n    let input = read();\n    tokens(input)\n}\n\nfn tokens() {}\n";

#[tokio::test]
async fn a_written_version_reads_back_and_hashes_as_its_file() {
    let root = tempfile::tempdir().unwrap();
    let repo = repository_with(root.path(), "repo", &[("parse.rs", PARSER)]);
    let blob = write(&repo, "edited in a buffer\n").await.unwrap();
    assert_eq!(read(&repo, &blob).await.unwrap(), "edited in a buffer\n");
    fs::write(repo.join("buffer.rs"), "edited in a buffer\n").unwrap();
    let hashed = hash(&repo, &["parse.rs", "buffer.rs"]).await.unwrap();
    let committed = git(&repo, &["rev-parse", "HEAD:parse.rs"]);
    assert_eq!(hashed, [committed.trim(), blob.as_str()]);
}

#[tokio::test]
async fn a_space_s_ref_keeps_exactly_the_versions_its_records_keep() {
    keeps_what_its_records_keep(repository).await;
}

#[tokio::test]
async fn a_space_s_ref_in_a_reftable_keeps_exactly_the_versions_its_records_keep() {
    keeps_what_its_records_keep(reftable_repository).await;
}

async fn keeps_what_its_records_keep(create: fn(&Path, &str) -> PathBuf) {
    let root = tempfile::tempdir().unwrap();
    let repo = create(root.path(), "repo");
    let reference = reference("w1");
    let (first, second) = (
        write(&repo, "first\n").await.unwrap(),
        write(&repo, "second\n").await.unwrap(),
    );
    keep(&repo, &reference, &[first.clone(), second.clone()])
        .await
        .unwrap();
    let mut expected = vec![first.clone(), second];
    expected.sort();
    assert_eq!(kept(&repo, &reference).await.unwrap(), expected);
    let by_space = kept_by_space(&repo).await.unwrap();
    assert_eq!(by_space, BTreeMap::from([("w1".to_owned(), expected)]));

    keep(&repo, &reference, std::slice::from_ref(&first))
        .await
        .unwrap();
    assert_eq!(kept(&repo, &reference).await.unwrap(), [first]);

    keep(&repo, &reference, &[]).await.unwrap();
    assert!(kept(&repo, &reference).await.unwrap().is_empty());
    assert!(kept_by_space(&repo).await.unwrap().is_empty());
}

#[tokio::test]
async fn a_lost_version_is_left_out_and_the_rest_kept() {
    let root = tempfile::tempdir().unwrap();
    let repo = repository_with(root.path(), "repo", &[("parse.rs", PARSER)]);
    let reference = reference("w1");
    let written = write(&repo, "written\n").await.unwrap();
    let lost = "c7ee1ca3387485c0d9ae95cbdd17478cbc1013b6".to_owned();
    let blobs = [written.clone(), lost];

    assert!(keep(&repo, &reference, &blobs).await.unwrap());
    assert_eq!(kept(&repo, &reference).await.unwrap(), [written]);
    assert!(!keep(&repo, &reference, &blobs).await.unwrap());
}

#[tokio::test]
async fn a_file_renamed_whole_is_found_where_it_went_unsaved() {
    let root = tempfile::tempdir().unwrap();
    let repo = repository_with(root.path(), "repo", &[("parse.rs", PARSER)]);
    let head: CommitId = git(&repo, &["rev-parse", "HEAD"]).trim().into();
    let edited = format!("{PARSER}\nfn more() {{}}\n");
    let blob = write(&repo, edited.as_str()).await.unwrap();
    fs::remove_file(repo.join("parse.rs")).unwrap();
    fs::create_dir(repo.join("syntax")).unwrap();
    fs::write(repo.join("syntax/parser.rs"), format!("{edited}// moved\n")).unwrap();

    let found = renamed(&repo, &head, "parse.rs", &blob).await.unwrap();
    assert_eq!(found.as_deref(), Some("syntax/parser.rs"));
    let lexer = write(&repo, "fn lex() {}\n").await.unwrap();
    let gone = renamed(&repo, &head, "lexer.rs", &lexer).await.unwrap();
    assert_eq!(gone, None);
}
