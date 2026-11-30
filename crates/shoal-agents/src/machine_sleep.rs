//! The machine's announced sleep, which holds the agent queue and keeps the
//! keep-awake loop from starting a lock until the machine wakes.
use tokio::sync::watch;

use crate::Agents;

/// Whether the platform announced a sleep the machine has not woken from.
pub struct MachineSleep(watch::Sender<bool>);

impl Default for MachineSleep {
    fn default() -> Self {
        Self(watch::Sender::new(false))
    }
}

impl Agents {
    /// The platform announced that the machine goes to sleep, or that it
    /// woke.
    pub fn machine_asleep(&self, asleep: bool) {
        self.agent_queue.sleep(asleep);
        self.machine_sleep.0.send_replace(asleep);
    }

    /// Whether the machine goes to sleep, which the keep-awake loop follows.
    pub(crate) fn machine_sleep(&self) -> watch::Receiver<bool> {
        self.machine_sleep.0.subscribe()
    }
}
