use tokio::sync::watch;

use crate::Agents;

pub struct MachineSleep(watch::Sender<bool>);

impl Default for MachineSleep {
    fn default() -> Self {
        Self(watch::Sender::new(false))
    }
}

impl Agents {
    pub fn machine_asleep(&self, asleep: bool) {
        self.agent_queue.sleep(asleep);
        self.machine_sleep.0.send_replace(asleep);
    }

    pub(crate) fn machine_sleep(&self) -> watch::Receiver<bool> {
        self.machine_sleep.0.subscribe()
    }
}
