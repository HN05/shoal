use super::*;

pub(super) fn clocks() -> Vec<StoredClock> {
    let clocks = serde_json::json!([
        {"scope": "global", "name": "unowned", "url": "https://forge.example/team/repo/issues/12",
            "unowned_since": 1_700_000_000, "held_until": 1_700_003_600},
        {"scope": "global", "name": "unowned", "url": "https://forge.example/team/repo/issues/13",
            "unowned_since": 1_700_000_100},
    ]);
    serde_json::from_value(clocks).unwrap()
}

fn tracked(number: u32, unowned_since: i64) -> Tracked {
    Tracked {
        url: issue(number),
        unowned_since: UnixTime::from_seconds(unowned_since),
        held_until: None,
    }
}

fn issue(number: u32) -> ItemRef {
    format!("https://forge.example/team/repo/issues/{number}")
        .parse()
        .unwrap()
}

#[test]
fn a_pass_drops_the_clocks_of_issues_gone_and_starts_those_of_new_ones() {
    let kept = [tracked(1, 0), tracked(2, 0)];
    let matched = HashSet::from([issue(2), issue(3)]);
    let Changes { gone, new } = changes(&kept, &matched);
    assert_eq!(gone, [&issue(1)]);
    assert_eq!(new, [&issue(3)]);
}

#[test]
fn the_longest_unowned_issue_comes_first_then_by_url() {
    let mut kept = vec![tracked(3, 5), tracked(2, 1), tracked(1, 5)];
    in_order(&mut kept);
    let urls: Vec<_> = kept.into_iter().map(|tracked| tracked.url).collect();
    assert_eq!(urls, [issue(2), issue(1), issue(3)]);
}
