use super::StoredBound;
use crate::time::UnixTime;

pub(super) fn bounds() -> Vec<StoredBound> {
    vec![StoredBound {
        run: "https://forge.example/team/repo/actions/runs/7"
            .parse()
            .unwrap(),
        name: "rust".to_owned(),
        labels: vec!["linux".to_owned(), "shoal".to_owned()].into(),
        bytes: 12 << 30,
        stopped_at: UnixTime::from_seconds(1_700_000_000),
    }]
}
