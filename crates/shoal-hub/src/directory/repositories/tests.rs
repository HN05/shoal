use rusqlite::Connection;
use serde_json::json;

use super::*;

fn database() -> Connection {
    crate::test_support::with_machines(&["desk", "laptop"])
}

fn registered(id: &str, name: &str) -> RegisteredRepository {
    serde_json::from_value(json!({"id": id, "number": 1, "name": name})).unwrap()
}

/// `id`, named `name`, of the origin `origin`, numbered `number` by its
/// machine.
fn of_origin(id: &str, origin: &str, number: u32) -> RegisteredRepository {
    serde_json::from_value(json!({"id": id, "number": number, "name": id, "origin": origin}))
        .unwrap()
}

/// The number the hub gave each of `member`'s repositories, by ID.
fn numbers(db: &mut Connection, member: &str) -> Vec<(String, u32)> {
    let tx = crate::test_support::write(db).unwrap();
    let mut numbers: Vec<_> = (numbers_of(&tx.state(), &MemberId::from(member.to_owned())))
        .into_iter()
        .map(|numbering| (numbering.repository.to_string(), numbering.number.get()))
        .collect();
    numbers.sort();
    numbers
}

fn replaced(db: &mut Connection, member: &str, repositories: &[RegisteredRepository]) {
    let tx = crate::test_support::write(db).unwrap();
    replace(&tx, &MemberId::from(member.to_owned()), repositories).unwrap();
    tx.commit().unwrap();
}

/// Each listed repository's machine and name.
fn listed(db: &mut Connection) -> Vec<(String, String)> {
    let tx = crate::test_support::write(db).unwrap();
    (read(&tx.state()).into_iter())
        .map(|listed| {
            (
                listed.machine.to_string(),
                listed.repository.repository.name,
            )
        })
        .collect()
}

#[test]
fn a_machine_s_report_replaces_its_repositories_alone() {
    let mut db = database();
    replaced(
        &mut db,
        "desk",
        &[registered("1", "web"), registered("2", "app")],
    );
    replaced(&mut db, "laptop", &[registered("1", "web")]);
    replaced(&mut db, "desk", &[registered("3", "api")]);
    assert_eq!(
        listed(&mut db),
        [
            ("desk".into(), "api".into()),
            ("laptop".into(), "web".into())
        ]
    );
}

#[test]
fn forgetting_a_machine_drops_its_repositories() {
    let mut db = database();
    replaced(&mut db, "desk", &[registered("1", "web")]);
    replaced(&mut db, "laptop", &[registered("1", "web")]);
    let tx = crate::test_support::write(&mut db).unwrap();
    crate::directory::forget(&tx, &MemberId::from("desk".to_owned())).unwrap();
    tx.commit().unwrap();
    assert_eq!(listed(&mut db), [("laptop".into(), "web".into())]);
}

#[test]
fn one_origin_has_one_number_on_every_machine() {
    let mut db = database();
    replaced(&mut db, "desk", &[of_origin("web", "forge/web", 1)]);
    let laptop = [
        of_origin("app", "forge/app", 1),
        of_origin("site", "forge/web", 2),
    ];
    replaced(&mut db, "laptop", &laptop);
    assert_eq!(numbers(&mut db, "desk"), [("web".into(), 1)]);
    assert_eq!(
        numbers(&mut db, "laptop"),
        [("app".into(), 2), ("site".into(), 1)]
    );
}

#[test]
fn two_checkouts_of_an_origin_on_one_machine_take_numbers_of_their_own() {
    let mut db = database();
    replaced(&mut db, "desk", &[of_origin("web", "forge/web", 5)]);
    let laptop = [
        of_origin("site", "forge/web", 1),
        of_origin("copy", "forge/web", 2),
    ];
    replaced(&mut db, "laptop", &laptop);
    let numbered = [("copy".into(), 2), ("site".into(), 5)];
    assert_eq!(numbers(&mut db, "laptop"), numbered);
    // The laptop takes the numbers and reports in their order.
    let renumbered = [
        of_origin("copy", "forge/web", 2),
        of_origin("site", "forge/web", 5),
    ];
    replaced(&mut db, "laptop", &renumbered);
    assert_eq!(numbers(&mut db, "laptop"), numbered);
    // The laptop removes the checkout that stood for the origin, so its
    // other checkout of the origin takes the number desk's holds.
    replaced(&mut db, "laptop", &renumbered[..1]);
    assert_eq!(numbers(&mut db, "laptop"), [("copy".into(), 5)]);
}

#[test]
fn the_last_checkout_of_an_origin_only_its_machine_registers_keeps_its_number() {
    let mut db = database();
    let laptop = [
        of_origin("site", "forge/web", 1),
        of_origin("copy", "forge/web", 2),
    ];
    replaced(&mut db, "laptop", &laptop);
    replaced(&mut db, "laptop", &laptop[1..]);
    assert_eq!(numbers(&mut db, "laptop"), [("copy".into(), 2)]);
}

#[test]
fn a_repository_that_gains_an_origin_takes_the_origin_s_number() {
    let mut db = database();
    replaced(&mut db, "laptop", &[of_origin("web", "forge/web", 2)]);
    replaced(&mut db, "desk", &[registered("notes", "notes")]);
    assert_eq!(numbers(&mut db, "desk"), [("notes".into(), 1)]);
    replaced(&mut db, "desk", &[of_origin("notes", "forge/web", 1)]);
    assert_eq!(numbers(&mut db, "desk"), [("notes".into(), 2)]);
}

#[test]
fn a_number_stays_held_while_a_summary_another_release_wrote_holds_it() {
    let mut db = database();
    let web = of_origin("web", "forge/web", 5);
    replaced(&mut db, "desk", std::slice::from_ref(&web));
    // Desk stays offline across the hub's upgrade.
    written_by_older(&mut db, |stored| stored.member_id.as_str() == "desk", &web);
    replaced(&mut db, "laptop", &[of_origin("app", "forge/app", 5)]);
    assert_eq!(numbers(&mut db, "laptop"), [("app".into(), 1)]);
}

#[test]
fn repositories_without_an_origin_take_numbers_of_their_own() {
    let mut db = database();
    replaced(&mut db, "desk", &[registered("notes", "notes")]);
    replaced(&mut db, "laptop", &[registered("notes", "notes")]);
    assert_eq!(numbers(&mut db, "desk"), [("notes".into(), 1)]);
    assert_eq!(numbers(&mut db, "laptop"), [("notes".into(), 2)]);
}

#[test]
fn a_number_frees_once_no_machine_registers_its_origin() {
    let mut db = database();
    replaced(&mut db, "desk", &[of_origin("web", "forge/web", 1)]);
    replaced(&mut db, "laptop", &[of_origin("web", "forge/web", 1)]);
    replaced(&mut db, "desk", &[]);
    replaced(&mut db, "laptop", &[of_origin("app", "forge/app", 2)]);
    replaced(&mut db, "desk", &[of_origin("api", "forge/api", 1)]);
    assert_eq!(numbers(&mut db, "desk"), [("api".into(), 1)]);
}

#[test]
fn a_report_that_crossed_the_hub_s_answer_keeps_the_numbers_it_gave() {
    let mut db = database();
    replaced(&mut db, "desk", &[of_origin("web", "forge/web", 1)]);
    let report = [
        of_origin("app", "forge/app", 1),
        registered("notes", "notes"),
    ];
    replaced(&mut db, "laptop", &report);
    let given = numbers(&mut db, "laptop");
    assert_eq!(given, [("app".into(), 2), ("notes".into(), 3)]);
    // Laptop lost that answer and reports its own numbers again, once desk
    // has freed 1.
    replaced(&mut db, "desk", &[]);
    replaced(&mut db, "laptop", &report);
    assert_eq!(numbers(&mut db, "laptop"), given);
}

#[test]
fn a_report_that_crossed_the_hub_s_answer_keeps_the_checkout_standing_for_its_origin() {
    let mut db = database();
    replaced(&mut db, "desk", &[of_origin("app", "forge/app", 1)]);
    let report = [
        of_origin("web", "forge/web", 1),
        of_origin("copy", "forge/web", 2),
    ];
    replaced(&mut db, "laptop", &report);
    let given = numbers(&mut db, "laptop");
    assert_eq!(given, [("copy".into(), 3), ("web".into(), 2)]);
    // Laptop lost that answer, and copy's own number is the origin's.
    replaced(&mut db, "laptop", &report);
    assert_eq!(numbers(&mut db, "laptop"), given);
}

#[test]
fn a_report_that_crossed_the_hub_s_answer_keeps_its_numbers_across_an_upgrade() {
    let mut db = database();
    replaced(&mut db, "desk", &[of_origin("app", "forge/app", 1)]);
    let report = [
        of_origin("web", "forge/web", 1),
        of_origin("copy", "forge/web", 2),
    ];
    replaced(&mut db, "laptop", &report);
    let given = numbers(&mut db, "laptop");
    // Laptop lost the answer, and the hub's upgrade leaves the summaries
    // it wrote unread.
    for repository in &report {
        written_by_older(
            &mut db,
            |stored| stored.repository_id == repository.id,
            repository,
        );
    }
    replaced(&mut db, "laptop", &report);
    assert_eq!(numbers(&mut db, "laptop"), given);
}

#[test]
fn forgetting_a_machine_frees_the_numbers_only_it_held() {
    let mut db = database();
    replaced(&mut db, "desk", &[of_origin("web", "forge/web", 1)]);
    let tx = crate::test_support::write(&mut db).unwrap();
    crate::directory::forget(&tx, &MemberId::from("desk".to_owned())).unwrap();
    tx.commit().unwrap();
    replaced(&mut db, "laptop", &[of_origin("app", "forge/app", 3)]);
    replaced(
        &mut db,
        "laptop",
        &[
            of_origin("api", "forge/api", 1),
            of_origin("app", "forge/app", 3),
        ],
    );
    assert_eq!(
        numbers(&mut db, "laptop"),
        [("api".into(), 1), ("app".into(), 3)]
    );
}

/// Keep `summary` as release 0.1.0 wrote it in each record `which` takes,
/// as an upgrade leaves the summaries a machine wrote before it.
fn written_by_older(
    db: &mut Connection,
    which: impl Fn(&StoredRepository) -> bool,
    summary: &RegisteredRepository,
) {
    let tx = crate::test_support::write(db).unwrap();
    let state = tx.state();
    for stored in state.all::<RepositoryKind>().filter(|stored| which(stored)) {
        let older = StoredRepository {
            summary: kept_messages::kept_by(Some("0.1.0"), summary),
            ..stored.clone()
        };
        tx.put(&RepositoryWriter::new(), older);
    }
    tx.commit().unwrap();
}

pub(super) fn repositories() -> Vec<StoredRepository> {
    let repository = |id: &str, number, release| StoredRepository {
        member_id: MemberId::from("laptop".to_owned()),
        repository_id: RepositoryId::from(id.to_owned()),
        number,
        summary: kept_messages::kept_by(release, &serde_json::json!({"name": "repo"})),
    };
    vec![
        repository("repo-0", Some(RepositoryNumber::new(1)), Some("0.26.1")),
        repository("repo-1", None, None),
    ]
}

pub(super) fn held_numbers() -> Vec<HeldNumber> {
    vec![
        HeldNumber {
            number: RepositoryNumber::new(1),
            origin: Some("git@forge.example:team/repo.git".to_owned()),
            member_id: None,
            repository_id: None,
        },
        HeldNumber {
            number: RepositoryNumber::new(2),
            origin: None,
            member_id: Some(MemberId::from("laptop".to_owned())),
            repository_id: Some(RepositoryId::from("repo-1".to_owned())),
        },
    ]
}
