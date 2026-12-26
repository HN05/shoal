//! The ongoing conditions of this machine, each with whom Shoal told of it,
//! so a condition is news once per recipient until it clears, as
//! `docs/design/coordination.md#machine-news` describes.
use std::collections::BTreeSet;

use anyhow::Result;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;
use shoal_states::states;
use shoal_store::{Key, State, Store, Write};

states!(Condition: Variants {
    MemoryPressure => "memory_pressure",
    BusyCpu => "busy_cpu",
    LowDisk => "low_disk",
    DiskProtection => "disk_protection",
    UnreadWorkMemory => "unread_work_memory",
    RunnerUnchanged => "runner_unchanged",
    SeedStale => "seed_stale",
    SeedUnremoved => "seed_unremoved",
    MergeQueueFailing => "merge_queue_failing",
    MergeQueueUnworked => "merge_queue_unworked",
});

shoal_store::stored_record! {
    /// An ongoing condition, by what it is and its cause.
    pub(crate) OngoingKind(Told) kind machine_conditions {
        fn key(told: &Told) -> Key {
            told.ongoing.key()
        }
    }
    schema = crate::SCHEMA;
    writer = OngoingWriter;
    samples = tests::told();
}

/// A condition that lasts until it clears, and what causes it now, such as
/// the filesystem that is low. Another cause is news of its own.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Ongoing {
    condition: Condition,
    cause: String,
}

impl Ongoing {
    pub fn new(condition: Condition, cause: impl Into<String>) -> Self {
        Self {
            condition,
            cause: cause.into(),
        }
    }

    /// One of several of `subject`, such as a repository's, which
    /// [`end_others`] ends together.
    pub fn of(condition: Condition, subject: &str, cause: impl std::fmt::Display) -> Self {
        Self::new(condition, format!("{}{cause}", prefix(subject)))
    }

    fn key(&self) -> Key {
        Key::of(&[self.condition.as_str(), &self.cause])
    }

    /// Whether Shoal has told nobody of it since it began.
    pub fn is_new(&self, state: &State) -> bool {
        state.get::<OngoingKind>(&self.key()).is_none()
    }

    /// Those of `recipients` who have not heard of it since it began.
    pub fn untold(&self, state: &State, recipients: Vec<SpaceId>) -> Vec<SpaceId> {
        let Some(told) = state.get::<OngoingKind>(&self.key()) else {
            return recipients;
        };
        (recipients.into_iter())
            .filter(|recipient| !told.recipients.contains(recipient))
            .collect()
    }

    /// Keep that `recipients` heard of it.
    pub fn tell(&self, tx: &Write<'_>, recipients: &[SpaceId]) {
        let earlier = tx.state().get::<OngoingKind>(&self.key()).cloned();
        let mut told = earlier.unwrap_or_else(|| Told {
            ongoing: self.clone(),
            recipients: BTreeSet::new(),
        });
        told.recipients.extend(recipients.iter().cloned());
        tx.put(&OngoingWriter::new(), told);
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub(crate) struct Told {
    ongoing: Ongoing,
    recipients: BTreeSet<SpaceId>,
}

/// The causes `condition` was reported for that `lasts` no longer holds for.
pub fn ended(state: &State, condition: Condition, lasts: impl Fn(&str) -> bool) -> Vec<Ongoing> {
    (state.all::<OngoingKind>())
        .map(|told| &told.ongoing)
        .filter(|ongoing| ongoing.condition == condition && !lasts(&ongoing.cause))
        .cloned()
        .collect()
}

/// End `condition` for each cause it was reported for that `lasts` no longer
/// holds for, so its return is news again.
pub async fn end(store: &Store, condition: Condition, lasts: impl Fn(&str) -> bool) -> Result<()> {
    let ended = ended(&store.state(), condition, lasts);
    if ended.is_empty() {
        return Ok(());
    }
    (store.write(move |tx| {
        clear(tx, &ended);
        Ok(())
    }))
    .await
}

/// [`end`] `condition` for each cause of `subject` but those of `lasting`.
pub async fn end_others(
    store: &Store,
    condition: Condition,
    subject: &str,
    lasting: &[Ongoing],
) -> Result<()> {
    let prefix = prefix(subject);
    let lasts = |cause: &str| {
        !cause.starts_with(&prefix) || lasting.iter().any(|ongoing| ongoing.cause == cause)
    };
    end(store, condition, lasts).await
}

fn prefix(subject: &str) -> String {
    format!("{subject}: ")
}

/// Forget whom Shoal told of each of `ended`.
pub fn clear(tx: &Write<'_>, ended: &[Ongoing]) {
    for ongoing in ended {
        tx.remove(&OngoingWriter::new(), &ongoing.key());
    }
}

#[cfg(test)]
mod tests;
