use std::time::Duration;

use anyhow::{Result, bail};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_protocol::{
    caffeine::{Caffeine, CaffeineEnd, KeepAwakeState},
    keep_awake::KeepAwake,
    time::UnixTime,
};
use shoal_store::{Key, State, Write};
use tokio::sync::{Mutex, watch};

use crate::{Agents, log};

const APPLY_GUARD: Duration = Duration::from_secs(30);

pub struct Caffeinated {
    standing: watch::Sender<Option<Standing>>,
    /// Held across each change's store write and publication, so changes
    /// publish in the order they commit.
    changes: Mutex<u64>,
}

impl Default for Caffeinated {
    fn default() -> Self {
        Self {
            standing: watch::Sender::new(None),
            changes: Mutex::new(0),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Standing {
    generation: u64,
    caffeine: Caffeine,
}

impl Standing {
    pub(crate) fn generation(self) -> u64 {
        self.generation
    }
}

impl Agents {
    pub async fn keep_caffeine(&self) -> Result<()> {
        let mut next = self.caffeine.changes.lock().await;
        let recorded = recorded(&self.store.state());
        let standing = recorded.map(|caffeine| Standing {
            generation: take(&mut next),
            caffeine,
        });
        self.caffeine.standing.send_replace(standing);
        Ok(())
    }

    pub fn caffeine(&self) -> Option<Caffeine> {
        let standing = *self.caffeine.standing.borrow();
        standing.map(|standing| standing.caffeine)
    }

    /// It returns once the keep-awake loop applied it, so a suspend the user
    /// runs next finds the inhibitor already released, and fails when the loop
    /// has not applied it in time.
    pub async fn caffeinate(&self, level: KeepAwake, ends: CaffeineEnd) -> Result<Caffeine> {
        let standing = self.record_caffeine(level, ends).await?;
        let applied = self.caffeine_applied(standing.generation);
        if tokio::time::timeout(APPLY_GUARD, applied).await.is_err() {
            bail!(
                "keep_awake = \"{level}\" is recorded, but this machine has not applied it within {} seconds",
                APPLY_GUARD.as_secs()
            );
        }
        Ok(standing.caffeine)
    }

    async fn record_caffeine(&self, level: KeepAwake, ends: CaffeineEnd) -> Result<Standing> {
        let mut next = self.caffeine.changes.lock().await;
        let caffeine = Caffeine {
            since: UnixTime::now(),
            level,
            ends,
        };
        self.store
            .write(move |tx| {
                record(tx, caffeine);
                Ok(())
            })
            .await?;
        let standing = Standing {
            generation: take(&mut next),
            caffeine,
        };
        self.caffeine.standing.send_replace(Some(standing));
        Ok(standing)
    }

    pub(crate) fn caffeine_stands(&self, generation: u64) -> bool {
        let standing = *self.caffeine.standing.borrow();
        standing.is_some_and(|standing| standing.generation == generation)
    }

    /// Ends only the caffeine that stands as this is called, since another may
    /// replace it by the time the change applies.
    pub async fn caffeine_woke(&self) {
        let standing = *self.caffeine.standing.borrow();
        if let Some(spent) =
            standing.filter(|standing| standing.caffeine.ends == CaffeineEnd::NextWake)
        {
            self.end_caffeine(spent, Ended::Woke).await;
        }
    }

    pub fn keep_awake(&self) -> KeepAwake {
        self.keep_awake_state().in_effect()
    }

    pub fn keep_awake_state(&self) -> KeepAwakeState {
        KeepAwakeState {
            configured: self.config.current().machine.keep_awake,
            caffeine: self.caffeine(),
        }
    }

    async fn end_caffeine(&self, spent: Standing, cause: Ended) {
        let _changing = self.caffeine.changes.lock().await;
        if *self.caffeine.standing.borrow() != Some(spent) {
            return;
        }
        let cleared = self.store.write(|tx| {
            clear(tx);
            Ok(())
        });
        if let Err(error) = cleared.await {
            log!("caffeine: could not end it: {error:#}");
            return;
        }
        self.caffeine.standing.send_replace(None);
        let level = spent.caffeine.level;
        log!("caffeine: keep_awake = \"{level}\" ended as {cause}");
    }
}

#[derive(Debug, Clone, Copy)]
enum Ended {
    Due,
    Woke,
}

impl std::fmt::Display for Ended {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Due => "its time came",
            Self::Woke => "the machine woke",
        })
    }
}

fn take(next: &mut u64) -> u64 {
    let generation = *next;
    *next += 1;
    generation
}

pub(crate) fn in_effect(configured: KeepAwake, standing: Option<Standing>) -> KeepAwake {
    standing.map_or(configured, |standing| standing.caffeine.level)
}

pub(crate) struct Following {
    changes: watch::Receiver<Option<Standing>>,
}

impl Following {
    pub(crate) fn new(agents: &Agents) -> Self {
        Self {
            changes: agents.caffeine.standing.subscribe(),
        }
    }

    pub(crate) async fn current(&mut self, agents: &Agents) -> Option<Standing> {
        let standing = *self.changes.borrow_and_update();
        let ends = standing.map(|standing| standing.caffeine.ends);
        match (standing, ends) {
            (Some(due), Some(CaffeineEnd::At(until))) if until <= UnixTime::now() => {
                agents.end_caffeine(due, Ended::Due).await;
                *self.changes.borrow_and_update()
            }
            _ => standing,
        }
    }

    pub(crate) async fn changed(&mut self, standing: Option<Standing>) {
        let due = async {
            match standing.map(|standing| standing.caffeine.ends) {
                Some(CaffeineEnd::At(until)) => {
                    tokio::time::sleep(until.duration_since(UnixTime::now())).await;
                }
                Some(CaffeineEnd::NextWake) | None => std::future::pending().await,
            }
        };
        tokio::select! {
            _ = self.changes.changed() => {}
            () = due => {}
        }
    }
}

shoal_store::stored_record! {
    pub(crate) CaffeineKind(StoredCaffeine) kind machine_caffeine {
        fn key(_caffeine: &StoredCaffeine) -> Key {
            Key::new(THE_CAFFEINE)
        }
    }
    schema = crate::SCHEMA;
    writer = CaffeineWriter;
    samples = vec![
        StoredCaffeine {
            level: KeepAwake::Always,
            since: UnixTime::from_seconds(1_795_721_037),
            until: None,
        },
        StoredCaffeine {
            level: KeepAwake::Work,
            since: UnixTime::from_seconds(1_795_721_037),
            until: None,
        },
        StoredCaffeine {
            level: KeepAwake::Finish,
            since: UnixTime::from_seconds(1_795_721_037),
            until: Some(UnixTime::from_seconds(1_795_724_637)),
        },
        StoredCaffeine {
            level: KeepAwake::Handover,
            since: UnixTime::from_seconds(1_795_721_037),
            until: None,
        },
        StoredCaffeine {
            level: KeepAwake::Off,
            since: UnixTime::from_seconds(1_795_721_037),
            until: None,
        },
    ];
}

const THE_CAFFEINE: &str = "machine";

#[derive(Clone, Copy, Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredCaffeine {
    level: KeepAwake,
    since: UnixTime,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    until: Option<UnixTime>,
}

fn recorded(state: &State) -> Option<Caffeine> {
    let StoredCaffeine {
        level,
        since,
        until,
    } = *state.get::<CaffeineKind>(&Key::new(THE_CAFFEINE))?;
    Some(Caffeine {
        since,
        level,
        ends: until.map_or(CaffeineEnd::NextWake, CaffeineEnd::At),
    })
}

fn record(tx: &Write, caffeine: Caffeine) {
    let Caffeine { since, level, ends } = caffeine;
    let until = match ends {
        CaffeineEnd::At(until) => Some(until),
        CaffeineEnd::NextWake => None,
    };
    let stored = StoredCaffeine {
        level,
        since,
        until,
    };
    tx.put(&CaffeineWriter::new(), stored);
}

fn clear(tx: &Write) {
    tx.remove(&CaffeineWriter::new(), &Key::new(THE_CAFFEINE));
}

#[cfg(test)]
mod tests;
