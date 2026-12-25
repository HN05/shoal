use std::collections::BTreeMap;

use shoal_ids::space_ids::SpaceId;
use shoal_protocol::hub::numbering::Revision;

use super::{PooledJob, RunLinks, StoredJob};

pub(super) fn jobs() -> Vec<StoredJob> {
    let job = |space: &str, handle: &str, job| StoredJob {
        space_id: SpaceId::from(space.to_owned()),
        origin: shoal_protocol::repository::OriginKey::stored("forge.example/team/repo"),
        handle: handle.to_owned(),
        job,
    };
    vec![
        job(
            "space-0",
            "h0",
            PooledJob {
                seen_in: Revision::new(1),
                recorded_in: None,
                links: BTreeMap::from([(
                    "laptop".to_owned().into(),
                    RunLinks {
                        polled_after: None,
                        spaces: Vec::new(),
                    },
                )]),
            },
        ),
        job(
            "space-1",
            "h1",
            PooledJob {
                seen_in: Revision::new(2),
                recorded_in: Some(Revision::new(3)),
                links: BTreeMap::from([(
                    "desk".to_owned().into(),
                    RunLinks {
                        polled_after: Some(Revision::new(2)),
                        spaces: vec!["work".into()],
                    },
                )]),
            },
        ),
        job(
            "space-2",
            "h2",
            PooledJob {
                seen_in: Revision::new(1),
                recorded_in: None,
                links: BTreeMap::new(),
            },
        ),
    ]
}
