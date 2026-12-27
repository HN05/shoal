use shoal_forge::test_support::snapshots::{state, watch_records};
use shoal_ids::member_ids::MemberId;

use super::*;
use crate::stand_in::path;

fn at(seconds: i64) -> UnixTime {
    UnixTime::from_seconds(seconds)
}

fn owner() -> SpaceId {
    SpaceId::from("space".to_owned())
}

fn id(id: &str) -> WatchId {
    WatchId::from(id.to_owned())
}

fn machine() -> Identity {
    Identity::Machine {
        id: MemberId::from("machine".to_owned()),
    }
}

/// One of each kind.
fn identities() -> Vec<Identity> {
    let url = || "https://forge.example/a/b/pulls/1".parse().unwrap();
    vec![
        Identity::Space { id: owner() },
        machine(),
        Identity::Repository {
            id: "repository".into(),
        },
        Identity::Alert { seq: 4 },
        Identity::Item { url: url() },
        Identity::Thread {
            space: owner(),
            number: 2,
        },
        Identity::Approval {
            space: owner(),
            number: 3,
        },
        Identity::ThreadPost {
            space: owner(),
            thread: 2,
            number: 5,
        },
        Identity::ItemPost {
            url: url(),
            number: 6,
        },
        Identity::Review {
            workspace: owner(),
            number: 7,
        },
        Identity::PrReview {
            url: url(),
            number: 8,
        },
    ]
}

pub(crate) fn watches() -> Vec<StoredWatch> {
    let rooted = (identities().into_iter().enumerate()).map(|(at, root)| StoredWatch {
        id: WatchId::from(format!("rooted {at}")),
        root: Some(root),
        ..begun_watches().remove(0)
    });
    begun_watches().into_iter().chain(rooted).collect()
}

fn begun_watches() -> Vec<StoredWatch> {
    vec![
        StoredWatch {
            id: id("watch"),
            owner: owner(),
            path: path("m1/s:-done"),
            root: Some(machine()),
            on: WatchedChanges::default(),
            created_at: at(1),
            begun: true,
            suspended: Some(Suspension {
                since: at(2),
                completions: 1,
            }),
            unread: vec!["machine 2".into()],
        },
        StoredWatch {
            id: id("new"),
            owner: SpaceId::root(),
            path: path("m:offline"),
            root: None,
            on: serde_json::from_str(r#"["added"]"#).unwrap(),
            created_at: at(3),
            begun: false,
            suspended: None,
            unread: Vec::new(),
        },
    ]
}

pub(crate) fn members() -> Vec<StoredMember> {
    let events = Position::Event {
        source: "machine".into(),
        last: 7,
    };
    let full = Member {
        identity: Identity::Space { id: owner() },
        selector: "s1".parse().unwrap(),
        name: Some("Named".into()),
        facts: Some(Facts::from_pairs(&[(
            "state".to_owned(),
            "done".to_owned(),
        )])),
        position: Some(events),
        partial: vec!["machine 2".into()],
        behind: true,
        late: true,
    };
    let bare = (identities().into_iter().skip(1)).map(|identity| Member {
        identity,
        selector: "r1/pr1".parse().unwrap(),
        name: None,
        facts: None,
        position: None,
        partial: Vec::new(),
        behind: false,
        late: false,
    });
    let items = (watch_records().into_iter().enumerate()).map(|(at, record)| Member {
        identity: Identity::Item {
            url: format!("https://forge.example/team/repo/pulls/{}", at + 1)
                .parse()
                .unwrap(),
        },
        position: Some(Position::Item {
            state: state(at),
            record: Box::new(record),
        }),
        ..full.clone()
    });
    (std::iter::once(full.clone()).chain(bare).chain(items))
        .map(|member| StoredMember {
            watch: id("watch"),
            member,
        })
        .collect()
}

pub(crate) fn changes() -> Vec<StoredChange> {
    let told = [
        What::Added {
            state: "state online".into(),
        },
        What::Removed,
        What::AccessLost,
        What::Fact(FactChange {
            fact: "state".into(),
            from: Some("online".into()),
            to: Some("offline".into()),
        }),
        What::Event {
            text: "linked: pr1".into(),
        },
        What::Gap {
            now: "state online".into(),
        },
        What::Fact(FactChange {
            fact: "agent".into(),
            from: None,
            to: Some("working".into()),
        }),
        What::Fact(FactChange {
            fact: "agent".into(),
            from: Some("working".into()),
            to: None,
        }),
        What::Removed,
        What::Removed,
        What::Removed,
    ];
    let identities = identities();
    assert_eq!(told.len(), identities.len(), "a change tells of each");
    (told.into_iter().zip(identities).zip(1..))
        .map(|((what, identity), number)| StoredChange {
            owner: owner(),
            number,
            watch: (number > 1).then(|| id("watch")),
            path: path("m1"),
            heard: Heard {
                identity,
                selector: "m1".parse().unwrap(),
                name: (number > 1).then(|| "desk".into()),
                what,
                at: at(4),
            },
        })
        .collect()
}

pub(crate) fn deliveries() -> Vec<StoredDelivery> {
    vec![
        StoredDelivery {
            owner: owner(),
            next: 12,
            alert: Some(SentAlert {
                alert: MarkedAlert { id: 5, seq: 9 },
                changes: vec![1, 2],
            }),
            dropped: 3,
            catching_up: true,
        },
        StoredDelivery::new(SpaceId::root()),
    ]
}
