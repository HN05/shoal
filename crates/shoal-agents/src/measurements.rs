//! Keeps what this machine measured of its memory, for whoever plans on it.
//! `docs/design/protection.md` gives the rules under What an action frees and
//! Overlap.
use std::time::Duration;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_core::host_readings::HostReadings;
use shoal_protocol::time::UnixTime;
use shoal_schedule::{
    overlap,
    relief::{Action, Relief, Reliefs, STANDS_FOR},
};
use shoal_store::{Key, State};

use crate::{Agents, log};

shoal_store::stored_record! {
    /// What the machine measured, of which it keeps one record.
    pub(crate) MeasuredKind(Stored) kind memory_measurements {
        fn key(_stored: &Stored) -> Key {
            Key::new(THE_MACHINE)
        }
    }
    schema = crate::SCHEMA;
    writer = MeasuredWriter;
    samples = vec![Stored {
        machine: Machine {
            ram: 32 << 30,
            disk_swap: 16 << 30,
            zram: 0,
        },
        reliefs: [StoredAction::Pause, StoredAction::Stop, StoredAction::Throttle]
            .map(|action| StoredRelief {
                at: UnixTime::from_seconds(1_798_000_000),
                action,
                short: true,
                held: 4 << 30,
                freed: 3 << 30,
                took_ms: 19_060,
                finished: true,
            })
            .into(),
        overlaps: vec![Overlapped {
            at: UnixTime::from_seconds(1_798_000_600),
            hurt: true,
        }],
    }];
}

const THE_MACHINE: &str = "machine";

/// Measurements predict only for the memory they were taken with.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema)]
struct Machine {
    ram: u64,
    disk_swap: u64,
    zram: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub(crate) struct Stored {
    machine: Machine,
    /// The oldest first.
    reliefs: Vec<StoredRelief>,
    /// The oldest first.
    overlaps: Vec<Overlapped>,
}

/// An overrun whose runs sharing memory through swap either helped or hurt.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct Overlapped {
    pub at: UnixTime,
    pub hurt: bool,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema)]
struct StoredRelief {
    at: UnixTime,
    action: StoredAction,
    short: bool,
    held: u64,
    freed: u64,
    took_ms: u64,
    finished: bool,
}

shoal_states::states! {
    /// The action that a stored measurement is of.
    StoredAction {
        Pause => "pause",
        Stop => "stop",
        Throttle => "throttle",
    }
}

/// What the machine measured with the RAM and swap it has now.
#[derive(Debug, Default)]
pub(crate) struct Measured {
    pub reliefs: Reliefs,
    /// The oldest first.
    overlaps: Vec<Overlapped>,
}

impl Measured {
    pub(crate) fn overlapped(&mut self, overlap: Overlapped) {
        self.overlaps.push(overlap);
        let surplus = self.overlaps.len().saturating_sub(overlap::KEPT);
        self.overlaps.drain(..surplus);
    }

    /// Whether each overlap that still stands at `now` hurt.
    pub(crate) fn hurt(&self, now: UnixTime) -> Vec<bool> {
        (self.overlaps.iter())
            .filter(|overlap| now.duration_since(overlap.at) < STANDS_FOR)
            .map(|overlap| overlap.hurt)
            .collect()
    }

    fn stored(&self, machine: Machine) -> Stored {
        Stored {
            machine,
            reliefs: self.reliefs.iter().map(StoredRelief::of).collect(),
            overlaps: self.overlaps.clone(),
        }
    }
}

impl Machine {
    fn read(host: &HostReadings) -> Option<Self> {
        let swap = host.swap_sizes().ok()?;
        Some(Self {
            ram: host.ram().ok()?,
            disk_swap: swap.disk,
            zram: swap.zram,
        })
    }

    /// Whether `other` has the same memory. The kernel reserves some RAM at
    /// boot, which differs a little from one boot to the next, and zram is
    /// often sized by the rest.
    fn is(&self, other: &Self) -> bool {
        let alike = |one: u64, other: u64| one.abs_diff(other) <= one.max(other) / 16;
        alike(self.ram, other.ram)
            && alike(self.disk_swap, other.disk_swap)
            && alike(self.zram, other.zram)
    }
}

impl StoredRelief {
    fn of(relief: &Relief) -> Self {
        Self {
            at: relief.at,
            action: match relief.action {
                Action::Pause => StoredAction::Pause,
                Action::Stop => StoredAction::Stop,
                Action::Throttle => StoredAction::Throttle,
            },
            short: relief.short,
            held: relief.held,
            freed: relief.freed,
            took_ms: u64::try_from(relief.took.as_millis()).unwrap_or(u64::MAX),
            finished: relief.finished,
        }
    }

    fn relief(&self) -> Relief {
        Relief {
            at: self.at,
            action: match self.action {
                StoredAction::Pause => Action::Pause,
                StoredAction::Stop => Action::Stop,
                StoredAction::Throttle => Action::Throttle,
            },
            short: self.short,
            held: self.held,
            freed: self.freed,
            took: Duration::from_millis(self.took_ms),
            finished: self.finished,
        }
    }
}

/// What was measured on `machine`: nothing once its RAM or swap changed.
fn measured(state: &State, machine: Machine) -> Measured {
    (state.get::<MeasuredKind>(&Key::new(THE_MACHINE)))
        .filter(|stored| stored.machine.is(&machine))
        .map(|stored| Measured {
            reliefs: stored.reliefs.iter().map(StoredRelief::relief).collect(),
            overlaps: stored.overlaps.clone(),
        })
        .unwrap_or_default()
}

impl Agents {
    /// None while the machine's RAM or swap cannot be read.
    pub(crate) fn measured(&self) -> Option<Measured> {
        Some(measured(&self.store.state(), Machine::read(&self.host)?))
    }

    /// Add a measurement. A machine whose RAM or swap cannot be read keeps
    /// nothing, since nothing would tell when it expires.
    pub(crate) async fn keep_measured(&self, add: impl FnOnce(&mut Measured) + Send + 'static) {
        let Some(machine) = Machine::read(&self.host) else {
            return;
        };
        let kept = (self.store)
            .write(move |tx| {
                let mut measured = measured(&tx.state(), machine);
                add(&mut measured);
                tx.put(&MeasuredWriter::new(), measured.stored(machine));
                Ok(())
            })
            .await;
        if let Err(error) = kept {
            log!("a measurement of memory was not kept: {error:#}");
        }
    }
}

#[cfg(test)]
mod tests;
