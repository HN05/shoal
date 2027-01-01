//! How long builds were held up, kept over a restart of the daemon.
use std::{collections::HashMap, time::Duration};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_protocol::time::UnixTime;
use shoal_schedule::plan::TimeHeldUp;
use shoal_store::{Key, State, Write};

use super::{RequestKey, ToStore};

shoal_store::stored_record! {
    pub(crate) HeldUpKind(StoredHeldUp) kind held_up_builds {
        fn key(held_up: &StoredHeldUp) -> Key {
            key(&held_up.request)
        }
    }
    schema = crate::SCHEMA;
    writer = HeldUpWriter;
    samples = vec![
        StoredHeldUp {
            request: RequestKey("waits".into()),
            seconds: 60,
            overdue_since: None,
            due: None,
        },
        StoredHeldUp {
            request: RequestKey("overdue".into()),
            seconds: 900,
            overdue_since: Some(UnixTime::from_seconds(1_798_000_600)),
            due: Some(UnixTime::from_seconds(1_798_001_200)),
        },
    ];
}

fn key(request: &RequestKey) -> Key {
    Key::new(request.0.as_str())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredHeldUp {
    request: RequestKey,
    seconds: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    overdue_since: Option<UnixTime>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    due: Option<UnixTime>,
}

pub fn held_up(state: &State) -> HashMap<RequestKey, TimeHeldUp> {
    (state.all::<HeldUpKind>())
        .map(|stored| {
            let time = TimeHeldUp {
                total: Duration::from_secs(stored.seconds),
                overdue_since: stored.overdue_since,
                due: stored.due,
            };
            (stored.request.clone(), time)
        })
        .collect()
}

pub fn store(tx: &Write<'_>, changes: &[ToStore]) {
    let writer = HeldUpWriter::new();
    for (request, time) in changes {
        match time {
            Some(time) => tx.put(
                &writer,
                StoredHeldUp {
                    request: request.clone(),
                    seconds: time.total.as_secs(),
                    overdue_since: time.overdue_since,
                    due: time.due,
                },
            ),
            None => drop(tx.remove(&writer, &key(request))),
        }
    }
}

#[cfg(test)]
mod tests {
    use shoal_store::test_support::{migrated_with, write_with};

    use super::*;
    use crate::migrations::TESTED;

    #[test]
    fn stored_times_are_read_back_until_they_are_dropped() {
        let mut db = migrated_with(TESTED).unwrap();
        let tx = write_with(&mut db, TESTED).unwrap();
        let request = RequestKey("build".into());
        let time = TimeHeldUp {
            total: Duration::from_secs(61),
            overdue_since: Some(UnixTime::from_seconds(5)),
            due: Some(UnixTime::from_seconds(9)),
        };

        store(&tx, &[(request.clone(), Some(time))]);
        assert_eq!(
            held_up(&tx.state()),
            HashMap::from([(request.clone(), time)])
        );
        store(&tx, &[(request, None)]);
        assert!(held_up(&tx.state()).is_empty());
    }
}
