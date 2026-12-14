use super::*;

pub(super) fn items() -> Vec<StoredItem> {
    vec![
        StoredItem {
            space_id: SpaceId::from("work"),
            relation: StoredRelation::Opened,
            kind: LinkKind::Issue,
            url: "https://forge.example/team/repo/issues/2".to_owned(),
            position: 1,
            details: Details {
                title: Some("Follow-up".to_owned()),
                created_at: UnixTime::from_seconds(1_700_000_000),
            },
        },
        StoredItem {
            space_id: SpaceId::from("work"),
            relation: StoredRelation::Related,
            kind: LinkKind::Ci,
            url: "https://forge.example/team/repo/actions/runs/3".to_owned(),
            position: 2,
            details: Details {
                title: None,
                created_at: UnixTime::from_seconds(1_700_000_100),
            },
        },
        StoredItem {
            space_id: SpaceId::from("work"),
            relation: StoredRelation::Opened,
            kind: LinkKind::Pr,
            url: "https://forge.example/team/repo/pulls/4".to_owned(),
            position: 3,
            details: Details {
                title: Some("Fix".to_owned()),
                created_at: UnixTime::from_seconds(1_700_000_200),
            },
        },
        StoredItem {
            space_id: SpaceId::from("plan"),
            relation: StoredRelation::Subject,
            kind: LinkKind::Issue,
            url: "https://forge.example/team/repo/issues/5".to_owned(),
            position: 1,
            details: Details {
                title: Some("Plan".to_owned()),
                created_at: UnixTime::from_seconds(1_700_000_300),
            },
        },
    ]
}

/// A run's record at `position`, recorded at `created_at`.
fn stored(run: u64, created_at: UnixTime, position: u64) -> StoredItem {
    StoredItem {
        space_id: SpaceId::from("work"),
        relation: StoredRelation::Related,
        kind: LinkKind::Ci,
        url: format!("https://forge.example/team/repo/actions/runs/{run}"),
        position,
        details: Details {
            title: None,
            created_at,
        },
    }
}

fn item(run: u64) -> Recorded {
    Recorded {
        relation: Relation::Related,
        kind: LinkKind::Ci,
        url: format!("https://forge.example/team/repo/actions/runs/{run}")
            .parse()
            .unwrap(),
        title: None,
    }
}

#[test]
fn items_go_in_the_order_they_were_recorded_then_by_position() {
    let at = UnixTime::from_seconds;
    let items = [
        stored(3, at(2), 1),
        stored(2, at(1), 3),
        stored(1, at(1), 2),
    ];
    let runs: Vec<_> = (in_order(items.iter()).into_iter())
        .map(|item| item.url.rsplit('/').next().unwrap().to_owned())
        .collect();
    assert_eq!(runs, ["1", "2", "3"]);
}

#[test]
fn a_record_again_keeps_its_time_and_takes_a_newly_known_title() {
    let at = UnixTime::from_seconds;
    let first = recorded(None, None, at(1));
    assert_eq!((first.title.as_deref(), first.created_at), (None, at(1)));
    let titled = recorded(Some(first), Some("Fix"), at(2));
    assert_eq!(
        (titled.title.as_deref(), titled.created_at),
        (Some("Fix"), at(1))
    );
    let again = recorded(Some(titled), None, at(3));
    assert_eq!(
        (again.title.as_deref(), again.created_at),
        (Some("Fix"), at(1))
    );
}

#[test]
fn a_retitle_reaches_each_relation_recorded_of_the_item() {
    let mut opened = item(1);
    opened.relation = Relation::Opened;
    let items = [opened, item(1), item(2)];
    let url = "https://forge.example/team/repo/actions/runs/1";
    assert_eq!(
        relations_of(&items, url),
        [Relation::Opened, Relation::Related]
    );
}
