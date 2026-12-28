use shoal_forge_types::{ci::runner::Trigger, numbers::PullNumber};
use shoal_protocol::repository::OriginKey;

use super::*;

fn rust() -> StoredJob {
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
        source: None,
    }
}

pub(super) fn jobs() -> Vec<StoredJob> {
    let lint = StoredJob {
        id: JobId::new(13),
        name: "lint".to_owned(),
        stopped_at: UnixTime::from_seconds(1_700_000_100),
        cut_off_by: None,
        ..rust()
    };
    let sourced = |id, name: &str, trigger| StoredJob {
        id: JobId::new(id),
        name: name.to_owned(),
        source: Some(JobSource {
            origin: OriginKey::of("https://forge.example/team/repo"),
            trigger,
        }),
        ..rust()
    };
    let pull = Trigger::Pull {
        number: PullNumber::new(4),
    };
    vec![
        rust(),
        lint,
        sourced(14, "docs", Trigger::Branch("fix-login".to_owned())),
        sourced(15, "audit", pull),
        sourced(16, "nightly", Trigger::Other),
    ]
}
