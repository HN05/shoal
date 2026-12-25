//! What each space's containers were last read to use, through the samples
//! that miss them.
use std::collections::HashMap;

use shoal_daemon_base::containers::ContainerUsage;
use shoal_ids::space_ids::SpaceId;
use tokio::time::Instant;

use super::{ContainerReadings, MissedReading, STALE};

/// What a sample knows of one space's containers.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ContainerReading {
    /// The sample read them at `read_at`.
    Measured {
        usage: ContainerUsage,
        read_at: Instant,
    },
    /// The sample missed them. The latest read that found them, at
    /// `read_at`, found `usage`.
    Stale {
        usage: ContainerUsage,
        read_at: Instant,
    },
    /// No read has found them since they appeared.
    Unread,
}

impl ContainerReading {
    /// What they hold as far as `now` can count on it: the latest read
    /// until it is [`STALE`].
    pub fn usable(&self, now: Instant) -> Option<ContainerUsage> {
        match *self {
            Self::Measured { usage, read_at } | Self::Stale { usage, read_at }
                if now.duration_since(read_at) <= STALE =>
            {
                Some(usage)
            }
            Self::Measured { .. } | Self::Stale { .. } | Self::Unread => None,
        }
    }

    fn missed(previous: Option<&Self>) -> Self {
        match previous {
            Some(Self::Measured { usage, read_at } | Self::Stale { usage, read_at }) => {
                Self::Stale {
                    usage: *usage,
                    read_at: *read_at,
                }
            }
            Some(Self::Unread) | None => Self::Unread,
        }
    }
}

/// The spaces with containers, as the runtime last listed them, and what
/// each was last read to use.
#[derive(Debug, Default)]
pub struct Containers {
    readings: HashMap<SpaceId, ContainerReading>,
    /// When the runtime last answered. A space whose containers started
    /// since is missing until it answers again.
    listed_at: Option<Instant>,
}

impl Containers {
    /// Follow `readings`, taken at `at`. A space the runtime no longer
    /// lists has no containers any more. One it lists but cannot read, or
    /// every space when the runtime does not answer, keeps its latest read.
    pub fn follow(&mut self, readings: ContainerReadings, at: Instant) -> Vec<MissedReading> {
        let readings = match readings {
            Ok(readings) => readings,
            Err(error) => {
                for reading in self.readings.values_mut() {
                    *reading = ContainerReading::missed(Some(&*reading));
                }
                return vec![MissedReading::Runtime(format!("{error:#}"))];
            }
        };
        self.listed_at = Some(at);
        let previous = std::mem::take(&mut self.readings);
        let mut missed = Vec::new();
        for (space, reading) in readings {
            let reading = match reading {
                Ok(usage) => ContainerReading::Measured { usage, read_at: at },
                Err(error) => {
                    missed.push(MissedReading::Workspace(
                        space.clone(),
                        format!("{error:#}"),
                    ));
                    ContainerReading::missed(previous.get(&space))
                }
            };
            self.readings.insert(space, reading);
        }
        missed
    }

    /// None for a space without containers.
    pub fn get(&self, space: &SpaceId) -> Option<&ContainerReading> {
        self.readings.get(space)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&SpaceId, &ContainerReading)> {
        self.readings.iter()
    }

    /// Whether `now` can count on what every space's containers hold, and
    /// on the runtime having listed each space that has some.
    pub fn complete(&self, now: Instant) -> bool {
        let listed = (self.listed_at).is_some_and(|at| now.duration_since(at) <= STALE);
        listed && (self.readings.values()).all(|reading| reading.usable(now).is_some())
    }

    /// Whether the latest reading read `space`'s containers, or found it
    /// has none.
    pub fn measured(&self, space: &SpaceId) -> bool {
        (self.readings.get(space))
            .is_none_or(|reading| matches!(reading, ContainerReading::Measured { .. }))
    }
}

#[cfg(test)]
mod tests;
