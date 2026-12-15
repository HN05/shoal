use super::*;

pub(super) fn jobs() -> Vec<StoredJob> {
    vec![
        StoredJob {
            run: "https://forge.example/team/repo/actions/runs/7"
                .parse()
                .unwrap(),
            id: JobId::new(12),
            repository_id: RepositoryId::from("repo".to_owned()),
            name: "rust".to_owned(),
            handle: None,
            stopped_at: UnixTime::from_seconds(1_700_000_000),
            cut_off_by: Some("the machine going to sleep".to_owned()),
        },
        StoredJob {
            run: "https://forge.example/team/repo/actions/runs/7"
                .parse()
                .unwrap(),
            id: JobId::new(13),
            repository_id: RepositoryId::from("repo".to_owned()),
            name: "lint".to_owned(),
            handle: None,
            stopped_at: UnixTime::from_seconds(1_700_000_100),
            cut_off_by: None,
        },
    ]
}
