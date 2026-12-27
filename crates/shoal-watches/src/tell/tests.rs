use shoal_ids::space_ids::SpaceId;
use shoal_ids::watch_ids::WatchId;
use shoal_protocol::time::UnixTime;

use super::*;
use crate::stand_in::{path, space};

fn change(number: i64, watched: &str, entity: &str, what: What) -> StoredChange {
    StoredChange {
        owner: SpaceId::from("owner".to_owned()),
        number,
        watch: Some(WatchId::from(watched.to_owned())),
        path: path(watched),
        heard: Heard {
            identity: space(entity),
            selector: entity.parse().unwrap(),
            name: None,
            what,
            at: UnixTime::from_seconds(number),
        },
    }
}

fn event(text: &str) -> What {
    What::Event {
        text: text.to_owned(),
    }
}

fn fact(from: Option<&str>, to: Option<&str>) -> What {
    What::Fact(FactChange {
        fact: "memory".into(),
        from: from.map(str::to_owned),
        to: to.map(str::to_owned),
    })
}

fn told(changes: &[StoredChange]) -> String {
    let changes: Vec<&StoredChange> = changes.iter().collect();
    let untold = Untold {
        changes: &changes,
        dropped: 0,
        catching_up: false,
    };
    let told = tell(&untold, |_| Access::Reads).unwrap();
    assert_eq!(told.changes.len(), changes.len(), "each is settled");
    let (_, changes) = told.message.split_once('\n').unwrap();
    changes.to_owned()
}

#[test]
fn a_fact_shows_each_value_it_went_through() {
    let crossed = [
        change(1, "m", "s3", fact(Some("ok"), Some("low"))),
        change(2, "m", "s3", fact(Some("low"), Some("ok"))),
    ];
    assert_eq!(told(&crossed), "s3: memory: ok → low → ok");
    let came = [change(1, "m", "s3", fact(None, Some("low")))];
    assert_eq!(told(&came), "s3: memory: low");
    let went = [change(1, "m", "s3", fact(Some("low"), None))];
    assert_eq!(told(&went), "s3: memory: low → none");
}

#[test]
fn a_fact_that_went_through_many_values_counts_them() {
    let changes: Vec<StoredChange> = (0..8)
        .map(|n| {
            let (from, to) = (n.to_string(), (n + 1).to_string());
            change(n, "m", "s3", fact(Some(&from), Some(&to)))
        })
        .collect();
    assert_eq!(told(&changes), "s3: memory: 0 → … → 8 (8 changes)");
}

#[test]
fn what_one_watch_saw_twice_stays_twice_beside_another_that_saw_it_too() {
    let changes = [
        change(1, "s", "s3", event("renamed")),
        change(2, "s", "s3", event("renamed")),
        change(3, "s3", "s3", event("renamed")),
        change(4, "s3", "s3", event("renamed")),
        change(5, "s3", "s3", event("linked")),
    ];
    assert_eq!(told(&changes), "s3:\n  renamed\n  renamed\n  linked");
}

#[test]
fn each_set_an_entity_joins_is_named() {
    let added = || What::Added {
        state: "state blocked".into(),
    };
    let changes = [
        change(1, "s", "s3", added()),
        change(2, "s:blocked", "s3", added()),
    ];
    assert_eq!(
        told(&changes),
        "s3:\n  now in s: state blocked\n  now in s:blocked: state blocked"
    );
}

#[test]
fn many_entities_without_a_known_change_share_a_line() {
    let changes: Vec<StoredChange> = (1..=7)
        .map(|n| {
            let now = "state open".to_owned();
            change(n, "s", &format!("s{n}"), What::Gap { now })
        })
        .chain([change(8, "s", "s9", event("linked"))])
        .collect();
    assert_eq!(
        told(&changes),
        "s9: linked\nShoal may have missed changes of these, which look the same: \
         s1, s2, s3, s4, s5, s6, s7."
    );
}

#[test]
fn a_message_stays_short_however_much_changed() {
    let long = "x".repeat(2 * MAX_LINE_BYTES);
    let changes: Vec<StoredChange> = (0..1000)
        .map(|n| {
            change(
                n,
                "s",
                &format!("s{}", n % 100 + 1),
                event(&format!("{n} {long}")),
            )
        })
        .collect();
    let told = told(&changes);
    assert!(told.len() < 2 * MAX_BYTES, "{}", told.len());
    assert!(told.ends_with("more entities changed."), "{told}");
}

#[test]
fn a_change_whose_access_is_undecided_waits() {
    let changes = [
        change(1, "s", "s3", event("linked")),
        change(2, "s", "s4", event("linked")),
    ];
    let changes: Vec<&StoredChange> = changes.iter().collect();
    let untold = Untold {
        changes: &changes,
        dropped: 0,
        catching_up: false,
    };
    let access = |identity: &Identity| match *identity == space("s3") {
        true => Access::Unknown,
        false => Access::Reads,
    };
    let told = tell(&untold, access).unwrap();
    assert_eq!(told.changes, [2]);
    assert!(!told.message.contains("s3"), "{}", told.message);
    assert_eq!(tell(&untold, |_| Access::Unknown), None);
}
