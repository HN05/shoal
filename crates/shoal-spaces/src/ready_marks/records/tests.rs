use super::*;

pub(super) fn marks() -> Vec<StoredMark> {
    vec![StoredMark {
        created_at: UnixTime::from_seconds(1),
    }]
}

fn ready(url: Option<&str>, created_at: i64) -> ReviewMark {
    ReviewMark {
        kind: None,
        url: url.map(|url| url.parse().unwrap()),
        created_at: UnixTime::from_seconds(created_at),
        warnings: Vec::new(),
    }
}

#[test]
fn marks_list_oldest_first_then_by_item() {
    let second = "https://forge.example/o/r/pulls/2";
    let first = "https://forge.example/o/r/pulls/1";
    let listed = oldest_first(vec![
        ready(Some(second), 2),
        ready(None, 3),
        ready(Some(first), 2),
    ]);
    let urls: Vec<_> = listed
        .iter()
        .map(|mark| mark.url.as_ref().map(ToString::to_string))
        .collect();
    assert_eq!(
        urls,
        [Some(first.to_owned()), Some(second.to_owned()), None]
    );
}
