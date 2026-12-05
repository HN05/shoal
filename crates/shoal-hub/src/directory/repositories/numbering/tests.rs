use super::*;

mod properties;

fn origin(origin: &str) -> Key {
    Key::Origin(origin.to_owned())
}

fn lone(member: &str, repository: &str) -> Key {
    Key::Lone {
        member: MemberId::from(member.to_owned()),
        repository: RepositoryId::from(repository.to_owned()),
    }
}

fn held(numbers: &[(Key, u32)]) -> BTreeMap<Key, RepositoryNumber> {
    (numbers.iter())
        .map(|(key, number)| (key.clone(), RepositoryNumber::new(*number)))
        .collect()
}

fn reported(repositories: &[(Key, u32)]) -> Vec<(Key, RepositoryNumber)> {
    (repositories.iter())
        .map(|(key, number)| (key.clone(), RepositoryNumber::new(*number)))
        .collect()
}

/// Every key of `held` and `reported`, as machines register them after
/// the report.
fn listed(
    held: &BTreeMap<Key, RepositoryNumber>,
    reported: &[(Key, RepositoryNumber)],
) -> HashSet<Key> {
    (held.keys().cloned())
        .chain(reported.iter().map(|(key, _)| key.clone()))
        .collect()
}

#[test]
fn an_origin_the_hub_numbers_keeps_its_number_on_another_machine() {
    let held = held(&[(origin("web"), 4)]);
    let reported = reported(&[(origin("web"), 1)]);

    let numbered = number(&held, &listed(&held, &reported), &reported);

    assert_eq!(numbered.numbers, [4]);
    assert_eq!(numbered.taken, []);
}

#[test]
fn a_new_repository_keeps_the_number_its_machine_gave_while_it_is_free() {
    let held = held(&[(origin("web"), 1)]);
    let reported = reported(&[(origin("app"), 3)]);

    let numbered = number(&held, &listed(&held, &reported), &reported);

    assert_eq!(numbered.numbers, [3]);
    assert_eq!(numbered.taken, [(origin("app"), 3.into())]);
}

#[test]
fn a_new_repository_whose_number_another_holds_takes_the_smallest_free_in_order() {
    let held = held(&[(origin("web"), 1), (origin("api"), 3)]);
    let reported = reported(&[(origin("app"), 1), (lone("laptop", "notes"), 3)]);

    let numbered = number(&held, &listed(&held, &reported), &reported);

    assert_eq!(numbered.numbers, [2, 4]);
}

#[test]
fn a_number_whose_origin_no_machine_registers_is_freed() {
    let held = held(&[(origin("web"), 1), (origin("app"), 2)]);
    let listed = HashSet::from([origin("app")]);
    let reported = reported(&[(origin("api"), 1)]);

    let numbered = number(&held, &listed, &reported);

    assert_eq!(numbered.freed, [1]);
    assert_eq!(numbered.numbers, [1]);
}

/// The keys of desk's checkouts, each its ID, origin and number, of which
/// the hub gave those of `given` the number beside their ID.
fn desk_keys(
    held: &BTreeMap<Key, RepositoryNumber>,
    checkouts: &[(&str, Option<&str>, u32)],
    given: &[(&str, u32)],
) -> Vec<Key> {
    let ids: Vec<_> = (checkouts.iter())
        .map(|(id, ..)| RepositoryId::from((*id).to_owned()))
        .collect();
    let checkouts: Vec<_> = (checkouts.iter().zip(&ids))
        .map(|((id, origin, number), repository)| Checkout {
            repository,
            origin: *origin,
            number: RepositoryNumber::new(*number),
            given: (given.iter())
                .find(|(given, _)| given == id)
                .map(|(_, number)| RepositoryNumber::new(*number)),
        })
        .collect();
    keys(&MemberId::from("desk".to_owned()), held, &checkouts)
}

#[test]
fn a_machine_s_first_checkout_of_an_origin_stands_for_it() {
    let checkouts = [
        ("web", Some("forge/web"), 1),
        ("copy", Some("forge/web"), 2),
        ("notes", None, 3),
    ];
    assert_eq!(
        desk_keys(&held(&[]), &checkouts, &[]),
        [
            origin("forge/web"),
            lone("desk", "copy"),
            lone("desk", "notes")
        ]
    );
}

#[test]
fn the_checkout_holding_an_origin_s_number_keeps_standing_for_it() {
    let checkouts = [
        ("copy", Some("forge/web"), 2),
        ("web", Some("forge/web"), 5),
    ];
    assert_eq!(
        desk_keys(&held(&[(origin("forge/web"), 5)]), &checkouts, &[]),
        [lone("desk", "copy"), origin("forge/web")]
    );
}

#[test]
fn the_checkout_the_hub_gave_an_origin_s_number_stands_for_it_whatever_its_machine_reports() {
    // Desk lost the hub's answer, so it reports the numbers it gave.
    let checkouts = [
        ("web", Some("forge/web"), 1),
        ("copy", Some("forge/web"), 2),
    ];
    let given = [("web", 2), ("copy", 3)];
    assert_eq!(
        desk_keys(&held(&[(origin("forge/web"), 2)]), &checkouts, &given),
        [origin("forge/web"), lone("desk", "copy")]
    );
}

#[test]
fn a_key_stays_held_while_a_row_holds_its_number_or_its_report_gives_it_back() {
    let held = held(&[
        (origin("web"), 1),
        (origin("app"), 2),
        (lone("desk", "copy"), 3),
        (origin("api"), 4),
    ]);
    let in_rows = HashSet::from([RepositoryNumber::new(1)]);
    let reported = reported(&[(lone("desk", "copy"), 3), (origin("api"), 7)]);

    let still = still_held(&held, &in_rows, &reported, &[]);

    assert_eq!(still, HashSet::from([origin("web"), lone("desk", "copy")]));
}

#[test]
fn a_key_whose_number_the_hub_gave_the_same_repository_stays_held() {
    let held = held(&[(origin("app"), 2), (lone("laptop", "notes"), 3)]);
    let given = reported(&[(origin("app"), 2), (lone("laptop", "notes"), 3)]);
    // The machine reports its own numbers, not having had the hub's.
    let reported = reported(&[(origin("app"), 1), (lone("laptop", "notes"), 1)]);

    let still = still_held(&held, &HashSet::new(), &reported, &given);

    assert_eq!(
        still,
        HashSet::from([origin("app"), lone("laptop", "notes")])
    );
}
