use super::*;

fn number(selector: &str) -> RepositoryNumber {
    let parsed = Selector::parse(selector).unwrap();
    let Selector::Repository(number) = parsed else {
        panic!("{parsed}");
    };
    number
}

#[test]
fn a_repository_names_the_repository_of_an_item_without_one() {
    let qualified = qualified(Selector::parse("pr42").unwrap(), number("r2")).unwrap();
    assert_eq!(qualified, Selector::parse("r2/pr42").unwrap());
    let same = qualified_in("r2/ci7", "r2").unwrap();
    assert_eq!(same, Selector::parse("r2/ci7").unwrap());
}

fn qualified_in(selector: &str, repository: &str) -> Result<Selector> {
    qualified(Selector::parse(selector).unwrap(), number(repository))
}

#[test]
fn a_repository_names_the_repository_of_what_a_post_or_review_follows() {
    for (selector, whole) in [
        ("i42/post3", "r2/i42/post3"),
        ("pr42/review1", "r2/pr42/review1"),
    ] {
        assert_eq!(qualified_in(selector, "r2").unwrap().to_string(), whole);
    }
}

#[test]
fn a_repository_refuses_an_item_of_another_or_an_entity_without_one() {
    let refused = [
        ("r1/pr42", "r2"),
        ("s3", "r2"),
        ("s3/t1", "r2"),
        ("s3/t1/post2", "r2"),
        ("s3/review1", "r2"),
    ];
    for (selector, repository) in refused {
        let refused = qualified_in(selector, repository);
        assert!(refused.is_err(), "{selector}: {refused:?}");
    }
}

#[tokio::test]
async fn the_named_repository_wins_over_one_with_the_same_item_number() {
    use crate::daemon::test_support::{manager, repository};
    let (root, manager) = manager().await;
    let mut numbers = Vec::new();
    for name in ["a", "b"] {
        let path = repository(root.path(), name);
        let registered = manager
            .repositories
            .register(path.to_str().unwrap().into(), None, None);
        registered.await.unwrap();
        let named = in_repository(
            &manager,
            Selector::parse("pr42").unwrap(),
            Some(shoal_protocol::repository::Selector::Value(name.into())),
        );
        numbers.push(named.await.unwrap());
    }
    assert_ne!(numbers[0], numbers[1], "{numbers:?}");
    let named = in_repository(&manager, Selector::parse("pr42").unwrap(), None);
    assert_eq!(named.await.unwrap(), Selector::parse("pr42").unwrap());
}
