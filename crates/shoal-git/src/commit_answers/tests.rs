use anyhow::bail;
use shoal_refs::CommitId;

use super::{CAPACITY, CommitAnswers, Key, settings::fingerprint};
use crate::test_support::repository;

fn id(number: usize) -> CommitId {
    format!("{number:040x}").as_str().into()
}

#[tokio::test]
async fn an_answer_is_remembered_for_its_commits_in_their_order() {
    let root = tempfile::tempdir().unwrap();
    let repo = repository(root.path(), "repo");
    let answers = CommitAnswers::new();
    let ask = async |first, second, answer: &str| {
        let answer = answer.to_owned();
        (answers.get(&repo, &id(first), &id(second), async || Ok(answer)))
            .await
            .unwrap()
    };
    assert_eq!(ask(1, 2, "first").await, "first");
    assert_eq!(ask(1, 2, "again").await, "first");
    assert_eq!(ask(2, 1, "reversed").await, "reversed");
}

#[tokio::test]
async fn a_failure_is_asked_again() {
    let root = tempfile::tempdir().unwrap();
    let repo = repository(root.path(), "repo");
    let answers = CommitAnswers::new();
    let (first, second) = (id(1), id(2));
    let failed = answers.get(&repo, &first, &second, async || bail!("no such commit"));
    assert!(failed.await.is_err());
    let answered = answers.get(&repo, &first, &second, async || Ok("found"));
    assert_eq!(answered.await.unwrap(), "found");
}

#[tokio::test]
async fn the_answers_stay_bounded() {
    let root = tempfile::tempdir().unwrap();
    let repo = repository(root.path(), "repo");
    let settings = fingerprint(&repo).await.unwrap();
    let answers = CommitAnswers::new();
    for number in 0..=CAPACITY {
        let (first, second) = (id(number), id(0));
        let key = Key {
            settings,
            first,
            second,
        };
        answers.answer(key, async || Ok(number)).await.unwrap();
    }
    assert!(answers.remembered().len() <= CAPACITY);
}
