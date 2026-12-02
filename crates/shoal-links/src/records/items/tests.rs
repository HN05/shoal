use super::*;

pub(super) fn details() -> Vec<Details> {
    vec![
        Details {
            title: Some("Follow-up".to_owned()),
            created_at: UnixTime::from_seconds(1_700_000_000),
        },
        Details {
            title: None,
            created_at: UnixTime::from_seconds(1_700_000_100),
        },
    ]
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
fn items_go_in_the_order_they_were_recorded_then_by_row() {
    let at = UnixTime::from_seconds;
    let rows = vec![
        ((at(2), 1), item(3)),
        ((at(1), 3), item(2)),
        ((at(1), 2), item(1)),
    ];
    let runs: Vec<_> = (in_order(rows).into_iter())
        .map(|item| item.url.url().rsplit('/').next().unwrap().to_owned())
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
