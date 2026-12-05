use super::*;

fn numbered(pairs: &[(&str, u32)]) -> Vec<(RepositoryId, RepositoryNumber)> {
    (pairs.iter())
        .map(|(id, number)| (RepositoryId::from(*id), RepositoryNumber::new(*number)))
        .collect()
}

#[test]
fn repositories_take_the_numbers_the_hub_gives_them() {
    let held = numbered(&[("web", 1), ("app", 2)]);
    let given = numbered(&[("web", 2), ("app", 5)]);
    assert_eq!(renumbering(&held, &given), given);
}

#[test]
fn a_repository_the_hub_has_not_numbered_yields_the_number_another_takes() {
    let held = numbered(&[("web", 1), ("new", 3), ("api", 4)]);
    let given = numbered(&[("web", 3), ("api", 4)]);
    assert_eq!(
        renumbering(&held, &given),
        numbered(&[("web", 3), ("new", 1)])
    );
}

#[test]
fn numbers_the_hub_leaves_as_they_are_change_nothing() {
    let held = numbered(&[("web", 1), ("new", 2)]);
    let given = numbered(&[("web", 1), ("gone", 2)]);
    assert_eq!(renumbering(&held, &given), []);
}

#[tokio::test]
async fn repositories_swap_numbers_in_one_write() {
    let fixture = crate::stand_in::Fixture::new().await;
    let repositories = &fixture.repositories;
    let mut ids = Vec::new();
    for name in ["web", "app"] {
        let path = shoal_core::test_support::repository(fixture.root.path(), name);
        let registered = repositories.register(path.to_str().unwrap().into(), None, None);
        ids.push(registered.await.unwrap().id);
    }

    let given = vec![(ids[0].clone(), 2.into()), (ids[1].clone(), 1.into())];
    repositories.take_numbers(given.clone()).await.unwrap();

    let mut listed: Vec<_> = (repositories.list().await.unwrap().into_iter())
        .map(|repository| (repository.id, repository.number))
        .collect();
    listed.sort();
    let mut given = given;
    given.sort();
    assert_eq!(listed, given);
}
