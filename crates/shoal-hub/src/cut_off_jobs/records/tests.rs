use shoal_protocol::forge::{ci::runner::Trigger, numbers::PullNumber};
use shoal_protocol::repository::OriginKey;

use super::*;

fn rust() -> StoredJob {
    StoredJob {
        run: "https://forge.example/team/repo/actions/runs/7"
            .parse()
            .unwrap(),
        job: JobId::new(12),
        member_id: "laptop".to_owned().into(),
        name: "rust".to_owned(),
        cut_off_by: "the machine going to sleep".to_owned(),
        handle: None,
        stopped_at: UnixTime::from_seconds(1_700_000_000),
        source: None,
    }
}

pub(super) fn jobs() -> Vec<StoredJob> {
    let sourced = |job, name: &str, trigger| StoredJob {
        job: JobId::new(job),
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
        sourced(13, "lint", Trigger::Branch("fix-login".to_owned())),
        sourced(14, "docs", pull),
        sourced(15, "nightly", Trigger::Other),
    ]
}
