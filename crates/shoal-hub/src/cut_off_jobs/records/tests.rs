use super::*;

pub(super) fn jobs() -> Vec<StoredJob> {
    vec![StoredJob {
        run: "https://forge.example/team/repo/actions/runs/7"
            .parse()
            .unwrap(),
        job: JobId::new(12),
        member_id: "laptop".to_owned().into(),
        name: "rust".to_owned(),
        cut_off_by: "the machine going to sleep".to_owned(),
        handle: None,
        stopped_at: UnixTime::from_seconds(1_700_000_000),
    }]
}
